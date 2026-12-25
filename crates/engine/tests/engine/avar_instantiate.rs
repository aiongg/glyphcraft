//! `variations.buildAvar`, `variations.planAvar` and `variations.plot` against hand-built cases,
//! `font.instantiate` at a location against the interpolation of the sources, and
//! `glyph.decomposeGlyphForAllMasters` in every master with undo and refused targets.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_engine::Session;
use glyphcraft_engine::interp::instance::{InterpOptions, instance_font};
use glyphcraft_engine::io::{SaveFormat, save};
use glyphcraft_engine::model::{Axis, Component, Font, Glyph, GlyphTable, Instance, Layer, Path, Shape};
use glyphcraft_model::plist::{Number, Value as Plist};
use glyphcraft_tables::sfnt::Flavour;
use glyphcraft_tables::{SfntFont, WriteOptions};
use serde_json::{Value, json};
use skrifa::instance::Size;
use skrifa::{FontRef, MetadataProvider};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A folder of this test's own that is emptied when the test ends, also when it fails.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("glyphcraft-avar-instantiate-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The names of the files in the folder, sorted.
    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ── A variable font built from two masters ──────────────────────────────────────────────────────

/// `I` is a stem from x 100 to 200 wide in Regular (wght 400, advance 300) and to 300 in Bold
/// (wght 700, advance 400). It has no instances: the user range of an axis is derived from the
/// weight classes of the instances, which would move the range away from the masters'.
fn weight_font() -> Font {
    let mut f = Font::new("Vary Sans");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let mut masters = (*f.masters).clone();
    masters[0].location = PerAxis::as_read(vec![400.0]);
    let mut bold = masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    bold.location = PerAxis::as_read(vec![700.0]);
    masters.push(bold);
    f.masters = Arc::new(masters);
    let mut glyphs: Vec<Arc<Glyph>> = f.glyphs.iter().filter(|g| matches!(g.name.as_str(), ".notdef" | "space")).cloned().collect();
    let mut i = Glyph::new("I");
    i.unicodes.push(0x49);
    for (master, right, width) in [("m01", 200.0, 300.0), ("m02", 300.0, 400.0)] {
        let mut l = Layer::new(master, width);
        l.shapes.push(Shape::Path(Path::rect(100.0, 0.0, right, 700.0)));
        i.layers.push(l);
    }
    glyphs.push(Arc::new(i));
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    f
}

fn build_variable(font: &Font) -> Vec<u8> {
    let options = Options { remove_overlap: false, ..Options::default() };
    compile_variable(font, None, &options, &VariableOptions::default()).unwrap().compiled.bytes
}

/// The right edge of the ink and the advance of `I`, at the font's default location or, for a
/// variable font, at `wght`.
fn ink(bytes: &[u8], wght: Option<f32>) -> (f32, f32) {
    let font = FontRef::new(bytes).unwrap();
    let gid = font.charmap().map('I').unwrap();
    let location = match wght {
        Some(w) => font.axes().location([("wght", w)]),
        None => font.axes().location::<[(&str, f32); 0]>([]),
    };
    let metrics = font.glyph_metrics(Size::unscaled(), &location);
    (metrics.bounds(gid).unwrap().x_max, metrics.advance_width(gid).unwrap())
}

fn tables(path: &FsPath) -> SfntFont {
    glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).unwrap()
}

#[test]
fn instantiate_at_a_location_matches_the_interpolation_of_the_masters() {
    let dir = Dir::new("instantiate");
    let mut font = weight_font();
    // Six bars that move as a whole: listing one point of each takes less room than every delta. For
    // the four points of `I` it does not, so its deltas are all written either way.
    let mut bars = Glyph::new("bars");
    for (master, left, width) in [("m01", 100.0, 300.0), ("m02", 200.0, 400.0)] {
        let mut l = Layer::new(master, width);
        l.shapes.extend((0..6).map(|i| f64::from(i) * 100.0).map(|y| Shape::Path(Path::rect(left, y, left + 100.0, y + 50.0))));
        bars.layers.push(l);
    }
    font.glyphs = GlyphTable::from_glyphs(font.glyphs.iter().cloned().chain([Arc::new(bars)]).collect());
    let input = dir.join("Vary.ttf");
    std::fs::write(&input, build_variable(&font)).unwrap();
    let before = std::fs::read(&input).unwrap();
    let mut s = Session::new();

    // The interpolation of the sources at the Medium instance: halfway to Bold would be 550.
    let mut with_medium = font.clone();
    with_medium.instances =
        Arc::new(vec![Instance { name: "Medium".into(), exports: true, location: PerAxis::as_read(vec![550.0]), ..Default::default() }]);
    let medium = instance_font(&with_medium, 0, &InterpOptions::default()).unwrap();
    let layer = &medium.glyph("I").unwrap().layers[0];
    let source_right = match &layer.shapes[0] {
        Shape::Path(p) => p.nodes.iter().map(|n| n.x).fold(f64::MIN, f64::max),
        other => panic!("{other:?}"),
    };
    assert_eq!((source_right, layer.width), (250.0, 350.0), "a hand calculation: 200 + 50 and 300 + 50");

    // The binary instance agrees with that, and with the variable font drawn at the location.
    let r = run(&mut s, "font.instantiate", json!({"input": input, "location": {"wght": 550}, "output": dir.join("at550.ttf")}));
    assert_eq!(r["results"][0]["static"], json!(true));
    assert_eq!(r["results"][0]["location"]["wght"], json!(550.0));
    let at550 = std::fs::read(dir.join("at550.ttf")).unwrap();
    assert_eq!(ink(&at550, None), (250.0, 350.0), "the static instance");
    assert_eq!(ink(&std::fs::read(&input).unwrap(), Some(550.0)), (250.0, 350.0), "the variable font at 550");
    assert!(tables(&dir.join("at550.ttf")).get(*b"fvar").is_none(), "no axis left");
    assert!(tables(&dir.join("at550.ttf")).get(*b"gvar").is_none(), "no variation data left");

    // Away from the middle: a quarter of the way is 100 + 25, and the end of the range is Bold.
    for (wght, want) in [(475.0, (225.0, 325.0)), (400.0, (200.0, 300.0)), (700.0, (300.0, 400.0))] {
        let out = dir.join(&format!("at{wght}.ttf"));
        run(&mut s, "font.instantiate", json!({"input": input, "location": {"wght": wght}, "output": out}));
        assert_eq!(ink(&std::fs::read(&out).unwrap(), None), want, "wght {wght}");
    }
    // `drop` pins the axis at its default; a value beyond the range is clamped to the end.
    run(&mut s, "font.instantiate", json!({"input": input, "location": {"wght": "drop"}, "output": dir.join("dropped.ttf")}));
    assert_eq!(ink(&std::fs::read(dir.join("dropped.ttf")).unwrap(), None), (200.0, 300.0));
    run(&mut s, "font.instantiate", json!({"input": input, "location": {"wght": 900}, "output": dir.join("clamped.ttf")}));
    // (The result echoes the location asked for; the font is what is clamped.)
    assert_eq!(ink(&std::fs::read(dir.join("clamped.ttf")).unwrap(), None), (300.0, 400.0));

    // A narrowed range keeps the axis, and the instance inside it still draws as the font does.
    run(
        &mut s,
        "font.instantiate",
        json!({"input": input, "location": {"wght": {"min": 400, "default": 550, "max": 700}}, "output": dir.join("narrow.ttf")}),
    );
    let narrow = std::fs::read(dir.join("narrow.ttf")).unwrap();
    assert_eq!(ink(&narrow, None), (250.0, 350.0), "the new default");
    assert_eq!(ink(&narrow, Some(700.0)), (300.0, 400.0), "the end of the range");

    // optimizeGvar false writes the deltas interpolation would infer too; the font draws the same.
    let every = dir.join("every.ttf");
    let range = json!({"wght": {"min": 400, "default": 550, "max": 700}});
    run(&mut s, "font.instantiate", json!({"input": input, "location": range, "optimizeGvar": false, "output": every}));
    let gvar = |path: &FsPath| tables(path).get(*b"gvar").unwrap().len();
    assert!(gvar(&every) > gvar(&dir.join("narrow.ttf")));
    assert_eq!(ink(&std::fs::read(&every).unwrap(), Some(700.0)), (300.0, 400.0));

    assert_eq!(std::fs::read(&input).unwrap(), before, "the input is not changed");
    assert!(s.documents().is_empty(), "a file command opens no document");
}

#[test]
fn instantiate_refuses_what_it_cannot_build_and_leaves_no_file() {
    let dir = Dir::new("instantiate-refused");
    let font = weight_font();
    let input = dir.join("Vary.ttf");
    std::fs::write(&input, build_variable(&font)).unwrap();
    let files = dir.files();
    let mut s = Session::new();

    let mut refuse = |p: Value| -> String {
        let e = s.execute("font.instantiate", &p).expect_err(&p.to_string()).to_string();
        assert_eq!(dir.files(), files, "{p}: a refused run leaves no file and no temporary file behind");
        e
    };
    refuse(json!({"input": input, "location": {"opsz": 12}, "static": true, "output": dir.join("a.ttf")}));
    refuse(json!({"input": input, "location": {"wght": 500}, "clamp": false, "output": dir.join("b.ttf")}));
    refuse(json!({"input": input, "indices": [5], "outputDir": dir.join("c")}));
    refuse(json!({"input": input, "named": "Bold", "outputDir": dir.join("d")}));
    refuse(json!({"input": input, "location": {"wght": "sideways"}, "output": dir.join("e.ttf")}));
    refuse(json!({"input": input, "location": {"wght": {"min": 600, "default": 500, "max": 700}}, "output": dir.join("f.ttf")}));
    refuse(json!({"input": input, "location": {"wght": 500}, "to": "otf", "output": dir.join("g.ttf")}));
    refuse(json!({"input": dir.join("missing.ttf"), "location": {"wght": 500}}));
    let e = refuse(json!({"input": input, "location": {"wght": 500}, "output": input}));
    assert!(!e.is_empty());
    // A static font has nothing to instantiate.
    let static_font = dir.join("Static.ttf");
    let at = run(&mut s, "font.instantiate", json!({"input": input, "location": {"wght": 500}, "output": static_font}));
    assert_eq!(at["results"][0]["static"], json!(true));
    let files = dir.files();
    let e = s.execute("font.instantiate", &json!({"input": static_font, "location": {"wght": 500}})).expect_err("a font without axes");
    assert!(!e.to_string().is_empty());
    assert_eq!(dir.files(), files);
}

// ── avar ────────────────────────────────────────────────────────────────────────────────────────

/// A TrueType font with only `head` and an `fvar` of wght 100–400–900 and wdth 75–100–125.
fn two_axis_font() -> Vec<u8> {
    let mut fvar: Vec<u8> = Vec::new();
    for v in [1u16, 0, 16, 2, 2, 20, 0, 12] {
        fvar.extend_from_slice(&v.to_be_bytes());
    }
    for (tag, lo, de, hi) in [(b"wght", 100i32, 400i32, 900i32), (b"wdth", 75, 100, 125)] {
        fvar.extend_from_slice(tag);
        for v in [lo, de, hi] {
            fvar.extend_from_slice(&(v << 16).to_be_bytes());
        }
        fvar.extend_from_slice(&[0, 0, 1, 0]);
    }
    let mut head = vec![0u8; 54];
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    let mut font = SfntFont::new(Flavour::TrueType);
    font.insert(*b"head", head);
    font.insert(*b"fvar", fvar);
    glyphcraft_tables::write(&font, &WriteOptions::default()).unwrap()
}

/// The segment map of an axis as (from, to) pairs in 2.14 steps.
fn segments(r: &Value, axis: &str) -> Vec<(f64, f64)> {
    r["segments"][axis].as_array().unwrap().iter().map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap())).collect()
}

const STEP: f64 = 16384.0;

#[test]
fn build_avar_writes_the_maps_of_a_designspace_and_rebuilds_them_from_the_font() {
    let dir = Dir::new("avar");
    let input = dir.join("V.ttf");
    std::fs::write(&input, two_axis_font()).unwrap();
    let mut s = Session::new();

    // The weight map takes user 100, 400, 700 and 900 to design 20, 80, 150 and 200. avar holds
    // normalised values: user 700 is (700 - 400) / 500 = 0.6, and design 150 on the design range
    // 20–200 with default 80 is (150 - 80) / (200 - 80) = 0.5833, both rounded to 2.14 steps.
    let ds = dir.join("V.designspace");
    std::fs::write(
        &ds,
        r#"<designspace format="5.0"><axes>
  <axis tag="wght" name="Weight" minimum="100" default="400" maximum="900">
    <map input="100" output="20"/><map input="400" output="80"/><map input="700" output="150"/><map input="900" output="200"/>
  </axis>
  <axis tag="wdth" name="Width" minimum="75" default="100" maximum="125"/>
</axes></designspace>"#,
    )
    .unwrap();
    let out = dir.join("mapped.ttf");
    let r = run(&mut s, "variations.buildAvar", json!({"font": input, "designspace": ds, "output": out}));
    assert_eq!((r["avar"].clone(), r["version"].clone()), (json!(true), json!(1)));
    let wght = segments(&r, "wght");
    assert_eq!(wght.first(), Some(&(-1.0, -1.0)));
    assert_eq!(wght.get(1), Some(&(0.0, 0.0)));
    assert_eq!(wght.get(2), Some(&(9830.0 / STEP, 9557.0 / STEP)), "0.6 and 0.58333");
    assert!(r["segments"].get("wdth").is_none() || segments(&r, "wdth").iter().all(|(a, b)| a == b), "the width map is the identity: {r}");
    assert_eq!(wght.last(), Some(&(1.0, 1.0)));
    // The same maps rebuilt from the output without a designspace: nothing moves.
    let again = run(&mut s, "variations.buildAvar", json!({"font": out, "output": dir.join("again.ttf")}));
    assert_eq!(segments(&again, "wght"), wght, "an avar table read back is written back unchanged");
    assert_eq!(tables(&dir.join("again.ttf")).get(*b"avar"), tables(&out).get(*b"avar"));
}

#[test]
fn build_avar_without_a_map_writes_no_table_and_cross_axis_maps_make_version_two() {
    let dir = Dir::new("avar-identity");
    let input = dir.join("V.ttf");
    std::fs::write(&input, two_axis_font()).unwrap();
    let mut s = Session::new();

    let plain = dir.join("plain.designspace");
    std::fs::write(
        &plain,
        r#"<designspace format="5.0"><axes>
  <axis tag="wght" name="Weight" minimum="100" default="400" maximum="900"/>
  <axis tag="wdth" name="Width" minimum="75" default="100" maximum="125"/>
</axes></designspace>"#,
    )
    .unwrap();
    let r = run(&mut s, "variations.buildAvar", json!({"font": input, "designspace": plain, "output": dir.join("none.ttf")}));
    assert_eq!(r["avar"], json!(false), "every map is the identity: {r}");
    assert!(tables(&dir.join("none.ttf")).get(*b"avar").is_none());

    // Heavy weights are narrower: at user weight 700 with the default width, width is 87.5.
    let cross = dir.join("cross.designspace");
    std::fs::write(
        &cross,
        r#"<designspace format="5.0"><axes>
  <axis tag="wght" name="Weight" minimum="100" default="400" maximum="900"/>
  <axis tag="wdth" name="Width" minimum="75" default="100" maximum="125"/>
  <mappings><mapping>
    <input><dimension name="Weight" xvalue="700"/><dimension name="Width" xvalue="100"/></input>
    <output><dimension name="Width" xvalue="87.5"/></output>
  </mapping></mappings>
</axes></designspace>"#,
    )
    .unwrap();
    let out = dir.join("cross.ttf");
    let r = run(&mut s, "variations.buildAvar", json!({"font": input, "designspace": cross, "output": out}));
    assert_eq!((r["avar"].clone(), r["version"].clone()), (json!(true), json!(2)), "{r}");
    let m = run(&mut s, "variations.mapCoordinates", json!({"font": out, "location": {"wght": 700}}));
    assert_eq!(m["location"]["wdth"], json!(-0.5), "(87.5 - 100) / 25: the cross-axis mapping moves the width: {m}");
    assert!((m["location"]["wght"].as_f64().unwrap() - 0.6).abs() < 1e-3, "{m}");
    let m = run(&mut s, "variations.mapCoordinates", json!({"font": out, "location": {"wght": 400}}));
    assert!(m["location"].get("wdth").is_none(), "at the default weight the width stays at its default: {m}");

    // Refused: an output that exists (with noClobber), a designspace that is not one, a font that
    // is not a font, and no leftover file.
    let files = dir.files();
    assert!(s.execute("variations.buildAvar", &json!({"font": input, "designspace": cross, "output": out, "noClobber": true})).is_err());
    assert!(s.execute("variations.buildAvar", &json!({"font": input, "designspace": input, "output": dir.join("x.ttf")})).is_err());
    assert!(s.execute("variations.buildAvar", &json!({"font": cross, "output": dir.join("y.ttf")})).is_err(), "a designspace is not a font");
    assert!(s.execute("variations.buildAvar", &json!({"font": dir.join("missing.ttf")})).is_err());
    assert_eq!(dir.files(), files);
}

#[test]
fn plan_avar_places_the_targets_evenly_and_plot_draws_the_font() {
    let dir = Dir::new("plan");
    let font = weight_font();
    let input = dir.join("Vary.ttf");
    std::fs::write(&input, build_variable(&font)).unwrap();
    let mut s = Session::new();

    // Measured over every glyph, `.notdef` and `space` stay as they are and dilute `I`'s growth:
    // the mean weight rises about 1.36 times, slightly faster than linearly, which the planner's
    // logarithmic interpolation of weight places within 0.01 of the identity, so no avar table.
    let r = run(&mut s, "variations.planAvar", json!({"font": input, "targets": {"wght": [400, 500, 600, 700]}, "output": dir.join("even.ttf")}));
    let wght = &r["axes"]["wght"];
    assert_eq!(wght["limits"], json!([400.0, 400.0, 700.0]));
    assert_eq!(r["avar"], json!(false), "{r}");
    assert!(tables(&dir.join("even.ttf")).get(*b"avar").is_none(), "no table for an identity map");
    assert_eq!(wght["mapping"], json!([]), "an identity plan lists no mapping: {r}");
    assert_eq!(wght["normalized"], json!([]), "{r}");

    // Measured on `I` alone, the ink doubles linearly from 400 to 700 while the planner expects
    // the weight to grow logarithmically, so the map bends: 450 lands where the ink is 2^(1/6)
    // times Regular's, at 400 + 300 × (2^(1/6) − 1) ≈ 436.7.
    let r = run(
        &mut s,
        "variations.planAvar",
        json!({"font": input, "targets": {"wght": [400, 450, 700]}, "glyphs": ["I"], "output": dir.join("bent.ttf")}),
    );
    assert_eq!(r["avar"], json!(true), "{r}");
    let mapping = r["axes"]["wght"]["mapping"].as_array().unwrap();
    assert_eq!(mapping.first().unwrap()[0], json!(400.0));
    assert_eq!(mapping.last().unwrap()[0], json!(700.0));
    let middle = mapping.iter().find(|m| m[0] == json!(450.0)).unwrap_or_else(|| panic!("{r}"));
    let expected = 400.0 + 300.0 * (2f64.powf(1.0 / 6.0) - 1.0);
    assert!((middle[1].as_f64().unwrap() - expected).abs() < 0.5, "{r}");
    assert!(tables(&dir.join("bent.ttf")).get(*b"avar").is_some());
    assert!(r["designspace"].as_str().unwrap().contains("<axis tag=\"wght\""), "{r}");

    // Refused: an axis the planner does not plan, a glyph that is not there, limits of the wrong
    // length, a pin that is not a pair; none writes a font.
    let files = dir.files();
    for p in [
        json!({"font": input, "targets": {"ital": [0, 1]}}),
        json!({"font": input, "glyphs": ["nothing"]}),
        json!({"font": input, "designLimits": {"wght": [400, 700]}}),
        json!({"font": input, "pins": {"wght": [[500]]}}),
        json!({"font": input, "targets": {"wght": "heavy"}}),
        json!({"font": dir.join("missing.ttf")}),
    ] {
        assert!(s.execute("variations.planAvar", &p).is_err(), "{p}");
        assert_eq!(dir.files(), files, "{p}");
    }

    // The plot of a variable font: one panel for its one region.
    let r = run(&mut s, "variations.plot", json!({"font": input}));
    assert_eq!(r["panels"], json!(1), "{r}");
    assert!(r["svg"].as_str().unwrap().starts_with("<svg"));
    assert!(s.execute("variations.plot", &json!({"font": input, "locations": [[0.0]]})).is_err(), "one input at a time");
    assert!(s.execute("variations.plot", &json!({})).is_err());
}

// ── glyph.decomposeGlyphForAllMasters ───────────────────────────────────────────────────────────

fn layer_in<'f>(f: &'f Font, glyph: &str, id: &str) -> &'f Layer {
    f.glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap()
}

/// The x range of each path in the layer, in drawing order.
fn spans(l: &Layer) -> Vec<(f64, f64)> {
    l.shapes
        .iter()
        .map(|s| match s {
            Shape::Path(p) => (p.nodes.iter().map(|n| n.x).fold(f64::MAX, f64::min), p.nodes.iter().map(|n| n.x).fold(f64::MIN, f64::max)),
            other => panic!("{other:?}"),
        })
        .collect()
}

fn master_layer(master: &str, shapes: Vec<Shape>) -> Layer {
    let mut l = Layer::new(master, 500.0);
    l.shapes = shapes;
    l
}

/// Two masters. `stem` is a bar 0–100 wide in m01 and 0–150 in m02. `mid` is `stem` moved by 200 plus its own
/// bar; `top` is `mid` moved by 1000. `plain` has no component and `locked` has one but is locked.
/// `top` also has a layer of its own that is not a master: it keeps its component.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        let mut m = f.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut f.masters).push(m);
        let mut add = |name: &str, layers: Vec<Layer>| {
            let mut g = Glyph::new(name);
            g.layers = layers;
            f.glyphs.push(g);
        };
        let rect = |x0: f64, x1: f64| Shape::Path(Path::rect(x0, 0.0, x1, 50.0));
        let comp = |base: &str, x: f64| Shape::Component(Component::new(base, x, 0.0));
        add("stem", vec![master_layer("m01", vec![rect(0.0, 100.0)]), master_layer("m02", vec![rect(0.0, 150.0)])]);
        add(
            "mid",
            vec![
                master_layer("m01", vec![comp("stem", 200.0), rect(400.0, 450.0)]),
                master_layer("m02", vec![comp("stem", 200.0), rect(400.0, 480.0)]),
            ],
        );
        let mut brace = master_layer("m01", vec![comp("mid", 0.0)]);
        brace.id = "brace".into();
        add("top", vec![master_layer("m01", vec![comp("mid", 1000.0)]), master_layer("m02", vec![comp("mid", 1000.0)]), brace]);
        add("plain", vec![master_layer("m01", vec![rect(0.0, 10.0)]), master_layer("m02", vec![rect(0.0, 20.0)])]);
        add("locked", vec![master_layer("m01", vec![comp("stem", 0.0)]), master_layer("m02", vec![comp("stem", 0.0)])]);
        f.glyph_mut("locked")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn decompose_for_all_masters_resolves_nested_components_in_each_master() {
    let mut s = session();
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "glyph.decomposeGlyphForAllMasters", json!({"glyphs": ["top"]}));
    assert_eq!(r["glyphs"], json!(["top"]));
    assert_eq!(r["skipped"], json!([]), "{r}");
    let f = s.font().unwrap();
    // Each master takes its own stem: the nested component of `mid` is resolved too, and the
    // offsets add up (1000 + 200, then 1000 for the bar).
    assert_eq!(spans(layer_in(f, "top", "m01")), [(1200.0, 1300.0), (1400.0, 1450.0)]);
    assert_eq!(spans(layer_in(f, "top", "m02")), [(1200.0, 1350.0), (1400.0, 1480.0)]);
    let brace = layer_in(f, "top", "brace");
    assert!(matches!(brace.shapes[0], Shape::Component(_)), "a layer that is not a master keeps its components");
    assert_eq!(layer_in(f, "mid", "m01").shapes.len(), 2, "the base glyphs are not touched");
    assert!(matches!(layer_in(f, "mid", "m01").shapes[0], Shape::Component(_)));

    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one undo gives back the font as it was");
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(spans(layer_in(s.font().unwrap(), "top", "m02")), [(1200.0, 1350.0), (1400.0, 1480.0)]);
}

#[test]
fn decompose_for_all_masters_skips_what_it_cannot_and_refuses_bad_targets() {
    let mut s = session();
    // Several glyphs: the ones that cannot be decomposed are listed, the others still are.
    let r = run(&mut s, "glyph.decomposeGlyphForAllMasters", json!({"glyphs": ["mid", "plain", "locked"]}));
    assert_eq!(r["glyphs"], json!(["mid"]));
    let skipped: Vec<(String, String)> = r["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["glyph"].as_str().unwrap().to_string(), v["reason"].as_str().unwrap().to_string()))
        .collect();
    assert!(skipped.iter().any(|(g, why)| g == "plain" && why.contains("no components")), "{skipped:?}");
    assert!(skipped.iter().any(|(g, why)| g == "locked" && why.contains("locked")), "{skipped:?}");
    assert_eq!(layer_in(s.font().unwrap(), "locked", "m01").shapes.len(), 1);
    assert!(matches!(layer_in(s.font().unwrap(), "locked", "m01").shapes[0], Shape::Component(_)), "a locked glyph keeps its component");
    assert_eq!(spans(layer_in(s.font().unwrap(), "mid", "m02")), [(200.0, 350.0), (400.0, 480.0)]);

    // Refused: the font is the very object it was, and no step was added.
    let steps = s.doc().unwrap().font.clone();
    for p in [
        json!({"glyph": "nothing"}),
        json!({"glyph": "plain"}),
        json!({"glyph": "locked"}),
        json!({"glyph": "top", "layer": "m01"}),
        json!({"glyphs": ["top"], "layers": ["brace"]}),
        json!({}),
    ] {
        let e = s.execute("glyph.decomposeGlyphForAllMasters", &p).expect_err(&p.to_string());
        assert!(!e.to_string().is_empty(), "{p}");
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &steps), "{p}: a refused command changed the font");
    }
}

/// Two instances of one name, the first of them left out because it lies beyond the masters: the file that is built is
/// the second one's and is reported as such.
#[test]
fn an_instance_left_out_does_not_pass_its_place_to_another_of_its_name() {
    let dir = Dir::new("one-name");
    let mut font = weight_font();
    let class = |weight: i64| {
        let mut i = Instance { name: "Regular".into(), exports: true, location: PerAxis::as_read(vec![weight as f64]), ..Default::default() };
        i.params.set("weightClass", Plist::Number(Number::int(weight)));
        i
    };
    font.instances = Arc::new(vec![class(1000), class(550)]);
    Arc::make_mut(&mut font.info).params.set(glyphcraft_interp::params::IGNORE_OUT_OF_BOUNDS, Plist::Bool(true));
    let input = dir.join("Vary.glyphcraft");
    save(&font, &input, SaveFormat::Native).unwrap();

    let mut s = Session::new();
    let mut build = |which: Value, folder: &str| {
        let mut p = json!({"input": input, "to": "ttf", "outputDir": dir.join(folder), "timestamp": 0});
        p.as_object_mut().unwrap().extend(which.as_object().unwrap().clone());
        let made = run(&mut s, "font.instantiate", p)["results"].clone();
        assert_eq!(made.as_array().unwrap().len(), 1, "{made}");
        (made[0]["location"].clone(), std::fs::read(made[0]["output"].as_str().unwrap()).unwrap())
    };
    let alone = build(json!({"indices": [1]}), "alone");
    let both = build(json!({"all": true}), "both");
    assert_eq!(ink(&alone.1, None), (250.0, 350.0), "halfway between the masters");
    assert_eq!(both.0, alone.0, "the location of the instance that was built");
    assert_eq!(both.1, alone.1);
}
