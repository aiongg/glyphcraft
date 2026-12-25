//! Interpolation and variable fonts end to end (M9 plan § 5): an agent that only runs commands,
//! as `engine.execute` does over the control channel, builds a two-master font with an
//! intermediate layer, alternate layers, a second axis with a virtual master, Axis Location and
//! an Axis Mappings point, checks it and exports the static instances and the variable font. The
//! font and the exported tables equal the fixture `m9_end_to_end.fixture.txt`; after a deliberate
//! change, rewrite it with `GLYPHCRAFT_BLESS=1 cargo test -p glyphcraft-engine --test engine
//! m9_end_to_end::` and review the diff.
//!
//! The same file holds the plan's "Undo and failure" measure (every font-changing step is one
//! undo step; refusals leave the very same font) and its "Never crash" inputs: fonts as a file
//! could hold them, with 65 axes, 2,000 masters, 100,000 mapping points, NaN and infinite
//! coordinates, 10,000 overlapping alternate ranges and 65,535 instances, run through the M9
//! commands. Each must answer with a result or a message, quickly.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glyphcraft_engine::model::plist::{Dict, Str, Value as PValue};
use glyphcraft_engine::model::{Axis, AxisRule, Font, Instance, Layer, Param, Path as ModelPath, Shape};
use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::Glyph as GlyfGlyph;
use skrifa::raw::tables::gsub::{SingleSubst, SubstitutionSubtables};
use skrifa::raw::tables::layout::Condition;
use skrifa::{FontRef, GlyphId, MetadataProvider};

const GLYPHS: [&str; 5] = ["a", "b", "o", "e", "dollar"];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn font_arc(s: &Session) -> Arc<Font> {
    Arc::clone(&s.doc().unwrap().font)
}

/// Runs a font-changing command and checks that it is one undo step: one `edit.undo` gives back
/// the very font it started from, and `edit.redo` the very font it made.
fn step(s: &mut Session, id: &str, p: Value) -> Value {
    let before = font_arc(s);
    let steps = s.doc().unwrap().history.undo.len();
    let out = run(s, id, p.clone());
    let after = font_arc(s);
    assert!(!Arc::ptr_eq(&before, &after), "{id} {p} changed nothing");
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{id} {p} is not one undo step");
    run(s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&before, &font_arc(s)), "{id} {p}: one undo did not give back the font");
    run(s, "edit.redo", json!({}));
    assert!(Arc::ptr_eq(&after, &font_arc(s)), "{id} {p}: redo did not give back the edited font");
    out
}

/// Runs a command that must be refused and leave the very same font; returns the message.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = font_arc(s);
    let message = match s.execute(id, &p) {
        Ok(out) => panic!("{id} {p}: expected a refusal, got {out}"),
        Err(EngineError::Internal(m)) => panic!("{id} {p}: failed unexpectedly instead of refusing: {m}"),
        Err(e) => e.to_string(),
    };
    assert!(Arc::ptr_eq(&before, &font_arc(s)), "{id} {p}: a refused command changed the font ({message})");
    message
}

fn rect(s: &mut Session, glyph: &str, layer: &str, x: f64, y: f64, width: f64, height: f64) {
    step(s, "path.addRectangle", json!({"glyph": glyph, "layer": layer, "x": x, "y": y, "width": width, "height": height}));
}

/// The agent's font, built with commands only. Returns the session, the Black master's id and
/// the replies worth checking.
fn nine_sans() -> (Session, String, Value) {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Nine Sans"}));
    let others: Vec<String> = ('A'..='Z').chain('a'..='z').map(String::from).filter(|n| !GLYPHS.contains(&n.as_str())).collect();
    step(&mut s, "glyph.removeGlyph", json!({"glyphs": others}));
    step(&mut s, "glyph.addGlyphs", json!({"text": "dollar"}));

    // Two masters on Weight: Thin at 100, Black at 900.
    step(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght"}));
    let thin = s.font().unwrap().masters[0].id.clone();
    step(&mut s, "font.master.set", json!({"masters": [thin], "name": "Thin", "axes": {"wght": 100}}));
    let black = step(&mut s, "font.master.add", json!({"name": "Black", "axes": {"wght": 900}}));
    let black = black["master"]["id"].as_str().unwrap().to_string();
    let drawn = [
        ("a", (40.0, 0.0, 30.0, 500.0, 300.0), (40.0, 0.0, 150.0, 500.0, 460.0)),
        ("b", (40.0, 0.0, 30.0, 700.0, 320.0), (40.0, 0.0, 170.0, 700.0, 420.0)),
        ("o", (40.0, 0.0, 300.0, 500.0, 380.0), (40.0, 0.0, 400.0, 500.0, 480.0)),
        ("e", (40.0, 0.0, 280.0, 500.0, 360.0), (40.0, 0.0, 380.0, 500.0, 460.0)),
        ("dollar", (60.0, -100.0, 30.0, 800.0, 300.0), (60.0, -100.0, 150.0, 800.0, 400.0)),
    ];
    for (glyph, t, b) in drawn {
        for (layer, (x, y, w, h, width)) in [(&thin, t), (&black, b)] {
            rect(&mut s, glyph, layer, x, y, w, h);
            step(&mut s, "spacing.setWidth", json!({"glyphs": [glyph], "layer": layer, "value": width}));
        }
    }

    // Black's .notdef: Thin's box with a hole.
    step(&mut s, "edit.copyLayerToLayer", json!({"glyphs": [".notdef"], "from": thin, "to": black}));

    // Instances at 400 (between the masters) and 1000 (beyond Black).
    step(&mut s, "font.instance.add", json!({"styleName": "Regular", "axes": {"wght": 400}, "weightClass": 400}));
    step(&mut s, "font.instance.add", json!({"styleName": "Ultra", "axes": {"wght": 1000}, "weightClass": 950}));

    // An intermediate layer in `e` at 400, drawn 30 units further right than it interpolates.
    let brace = step(&mut s, "layers.addIntermediate", json!({"glyph": "e", "location": {"wght": 400}}));
    let brace_id = brace["layer"].as_str().unwrap().to_string();
    step(&mut s, "path.transformations", json!({"glyph": "e", "layer": brace_id, "translate": {"x": 30, "y": 0}}));

    // Alternate layers [600‹wg] in `dollar` on both masters, with a bar the master layers lack.
    let backup = step(&mut s, "layers.addBackupLayer", json!({"glyphs": ["dollar"], "master": thin, "name": "Bar"}));
    let backup = backup["layer"].as_str().unwrap().to_string();
    let alternate =
        step(&mut s, "layers.setAlternate", json!({"glyph": "dollar", "layer": backup, "ranges": {"wght": {"min": 600}}, "allMasters": true}));
    let alternates: Vec<(String, String)> = s
        .font()
        .unwrap()
        .glyph("dollar")
        .unwrap()
        .layers
        .iter()
        .filter(|l| !l.info.attrs.axis_rules.is_empty())
        .map(|l| (l.id.clone(), l.master.clone()))
        .collect();
    assert_eq!(alternates.len(), 2, "one alternate layer per master: {alternate}");
    for (id, master) in &alternates {
        let (bar, height) = if *master == thin { (200.0, 20.0) } else { (320.0, 60.0) };
        rect(&mut s, "dollar", id, 20.0, 300.0, bar, height);
    }

    // A second axis whose only source is a virtual master, drawn as an intermediate layer in `o`.
    step(&mut s, "font.axes.add", json!({"name": "Contrast", "tag": "CNTR"}));
    let virtual_master = json!([{"Axis": "Weight", "Location": 100}, {"Axis": "Contrast", "Location": 100}]);
    step(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Virtual Master", "value": virtual_master}));
    let contrast = step(&mut s, "layers.addIntermediate", json!({"glyph": "o", "location": {"wght": 100, "CNTR": 100}}));
    let contrast_id = contrast["layer"].as_str().unwrap().to_string();
    step(&mut s, "path.transformations", json!({"glyph": "o", "layer": contrast_id, "scale": {"x": 150, "y": 100}}));

    // Axis Location for both masters, then a mapping point that bends Weight.
    for (master, weight) in [("Thin", 100), ("Black", 900)] {
        let location = json!([{"Axis": "Weight", "Location": weight}, {"Axis": "Contrast", "Location": 0}]);
        step(&mut s, "font.customParameters.add", json!({"scope": "master", "targets": [master], "name": "Axis Location", "value": location}));
    }
    let mapping = step(&mut s, "axisMappings.addPoint", json!({"axis": "wght", "internal": 400, "external": 300}));

    let replies = json!({"intermediate": brace, "alternate": alternate, "virtual": contrast, "mapping": mapping});
    (s, black, replies)
}

/// The origin parameter set in an opened designspace is where the variable font starts and what the
/// saved file says; the default another tool then writes is where the next export starts.
#[test]
fn a_designspace_and_its_variable_font_start_from_the_origin_set_last() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-m9-origin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Nine.designspace");
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Nine Sans"}));
    let others: Vec<String> = ('A'..='Z').chain('a'..='z').map(String::from).filter(|n| n != "a").collect();
    step(&mut s, "glyph.removeGlyph", json!({"glyphs": others}));
    step(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght"}));
    let thin = s.font().unwrap().masters[0].id.clone();
    step(&mut s, "font.master.set", json!({"masters": [thin], "name": "Thin", "axes": {"wght": 100}}));
    let black = step(&mut s, "font.master.add", json!({"name": "Black", "axes": {"wght": 900}}));
    let black = black["master"]["id"].as_str().unwrap().to_string();
    rect(&mut s, "a", &thin, 40.0, 0.0, 30.0, 500.0);
    rect(&mut s, "a", &black, 40.0, 0.0, 150.0, 500.0);
    step(&mut s, "edit.copyLayerToLayer", json!({"glyphs": [".notdef"], "from": thin, "to": black}));
    run(&mut s, "file.saveAs", json!({ "path": path }));

    let start = |s: &mut Session, to: &str| {
        let out = run(s, "file.exportVariable", json!({"destination": dir.join(to), "timestamp": 0}));
        let bytes = std::fs::read(out["fonts"][0]["files"][0]["path"].as_str().unwrap()).unwrap();
        FontRef::new(&bytes).unwrap().fvar().unwrap().axes().unwrap()[0].default_value().to_f64()
    };
    let origin = |s: &Session| s.font().unwrap().info.params.get("Variable Font Origin").and_then(PValue::as_str).map(str::to_string);
    let open = || {
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": path }));
        s
    };
    let mut s = open();
    assert_eq!((origin(&s), start(&mut s, "as-saved")), (None, 100.0));
    step(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Variable Font Origin", "value": black}));
    assert_eq!(start(&mut s, "set"), 900.0);
    run(&mut s, "file.save", json!({}));
    let mut s = open();
    assert_eq!((origin(&s), start(&mut s, "opened")), (Some(black), 900.0));
    let document = std::fs::read_to_string(&path).unwrap();
    assert!(document.contains(" default=\"900\""), "{document}");
    std::fs::write(&path, document.replacen(" default=\"900\"", " default=\"100\"", 1)).unwrap();
    // The document is the one first saved again: nothing in it says that a parameter was ever set.
    let mut s = open();
    assert_eq!((origin(&s), start(&mut s, "moved")), (None, 100.0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_agent_builds_and_exports_a_variable_font() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-m9-end-to-end-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (mut s, _, replies) = nine_sans();
    let mut fixture = String::new();
    writeln!(fixture, "# replies\n{}", serde_json::to_string_pretty(&replies).unwrap()).unwrap();
    writeln!(fixture, "# font").unwrap();
    describe_font(&mut fixture, &mut s);

    // The intermediate layer is what the glyph interpolates to at 400.
    let at = run(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "e", "location": {"wght": 400}}));
    let brace = s.font().unwrap().glyph("e").unwrap().layers.iter().find(|l| !l.info.attrs.coordinates.is_empty()).unwrap().clone();
    assert_eq!(at["layer"]["width"].as_f64().unwrap(), brace.width, "{at}");
    // Halfway between the masters on `a`, after the axis mapping: 400 is internal.
    let a = run(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "a", "location": {"wght": 500}}));
    assert_eq!(a["layer"]["width"].as_f64().unwrap(), 380.0, "{a}");

    // Preview the 400 instance and check compatibility.
    let preview = run(&mut s, "preview.render", json!({"glyphs": GLYPHS, "instance": "Regular", "size": 64}));
    assert!(!preview["instance"].is_null(), "{preview}");
    assert_eq!(preview["glyphs"].as_array().unwrap().len(), GLYPHS.len(), "{preview}");
    let compat = run(&mut s, "interpolation.checkCompatibility", json!({}));
    assert_eq!(compat["incompatible"], json!([]), "{compat}");
    assert!(compat["checked"].as_u64().unwrap() >= GLYPHS.len() as u64, "{compat}");

    // Static instances: Regular between the masters, Ultra extrapolated beyond Black.
    let statics = run(&mut s, "file.exportStatic", json!({"destination": dir.join("static"), "timestamp": 0}));
    writeln!(fixture, "# static export\nskipped {}", statics["skipped"]).unwrap();
    let fonts = statics["fonts"].as_array().unwrap();
    let names: Vec<&str> = fonts.iter().map(|f| f["instance"].as_str().unwrap()).collect();
    assert_eq!(names, ["Regular", "Ultra"], "{statics}");
    let mut widths = Vec::new();
    for f in fonts {
        let path = PathBuf::from(f["files"][0]["path"].as_str().unwrap());
        let bytes = std::fs::read(&path).unwrap();
        writeln!(fixture, "## {} ({})", f["instance"].as_str().unwrap(), path.file_name().unwrap().to_string_lossy()).unwrap();
        widths.push(describe_static(&mut fixture, &bytes));
    }
    // `a` grows 160 units per 800 of Weight: 400 lies 3/8 of the way, 1000 lies 1/8 beyond Black.
    assert_eq!(widths, [vec![("a".to_string(), 360)], vec![("a".to_string(), 480)]]);

    // The variable font: the Ultra instance lies outside the axes and stays out of fvar.
    let variable = run(&mut s, "file.exportVariable", json!({"destination": dir.join("variable"), "timestamp": 0}));
    let fonts = variable["fonts"].as_array().unwrap();
    assert_eq!(fonts.len(), 1, "{variable}");
    writeln!(fixture, "# variable export\nwarnings {} {}", variable["warnings"], fonts[0]["warnings"]).unwrap();
    let bytes = std::fs::read(fonts[0]["files"][0]["path"].as_str().unwrap()).unwrap();
    let vf = describe_variable(&mut fixture, &bytes);
    assert_eq!(vf.instances, ["Regular"], "only the instance inside the axes is named");
    assert_eq!(vf.axes, ["wght 100 100 900", "CNTR 0 0 100"]);
    // At user Weight 300 the mapping point gives internal 400: the Regular instance's advance.
    assert_eq!(vf.a_advances, ["300", "360", "460", "300"]);
    assert!(vf.substitutions.iter().any(|(from, _)| from == "dollar"), "dollar is swapped at heavy weights: {:?}", vf.substitutions);

    check_fixture(&fixture);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Compares `text` with the fixture, or writes it when `GLYPHCRAFT_BLESS` is set.
fn check_fixture(text: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/engine/m9_end_to_end.fixture.txt");
    if std::env::var_os("GLYPHCRAFT_BLESS").is_some() {
        std::fs::write(&path, text).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    if let Some((i, (w, g))) = want.lines().zip(text.lines()).enumerate().find(|(_, (w, g))| w != g) {
        panic!(
            "the result differs from {} at line {}:\nwant {w}\ngot  {g}\n(set GLYPHCRAFT_BLESS=1 to rewrite it after a deliberate change)",
            path.display(),
            i + 1
        );
    }
    assert_eq!(want.lines().count(), text.lines().count(), "the result and {} differ in length", path.display());
}

fn num(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == 0.0 { "0".into() } else { format!("{r}") }
}

/// The font as the commands left it: axes, masters, instances, the font's parameters and every
/// layer of the five glyphs, without the layer ids (ids are named by the layer's place instead).
fn describe_font(out: &mut String, s: &mut Session) {
    let params = run(s, "font.customParameters.list", json!({"scope": "font"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    let master_params: Vec<Value> = ids.iter().map(|id| run(s, "font.customParameters.list", json!({"scope": "master", "target": id}))).collect();
    let font = s.font().unwrap();
    for a in font.axes.iter() {
        writeln!(out, "axis {} {} hidden={}", a.name, a.tag, a.hidden).unwrap();
    }
    let master_name = |id: &str| font.masters.iter().find(|m| m.id == id).map_or_else(|| format!("?{id}"), |m| m.name.clone());
    for (m, p) in font.masters.iter().zip(&master_params) {
        writeln!(out, "master {} {:?} {p}", m.name, m.location.in_order(&font.axes)).unwrap();
    }
    for i in font.instances.iter() {
        writeln!(out, "instance {} {:?} exports={}", i.name, i.location.in_order(&font.axes), i.exports).unwrap();
    }
    writeln!(out, "font parameters {params}").unwrap();
    for name in GLYPHS {
        let g = font.glyph(name).unwrap();
        writeln!(out, "glyph {name} {:?}", g.unicodes).unwrap();
        for l in &g.layers {
            let rules: Vec<(Option<f64>, Option<f64>)> = l.info.attrs.axis_rules.in_order(&font.axes).iter().map(|r| (r.min, r.max)).collect();
            write!(
                out,
                "  layer {:?} of {} width {} coordinates {:?} rules {rules:?}:",
                l.info.name,
                master_name(&l.master),
                num(l.width),
                l.info.attrs.coordinates.in_order(&font.axes)
            )
            .unwrap();
            for shape in &l.shapes {
                if let Shape::Path(p) = shape {
                    let nodes: Vec<String> = p.nodes.iter().map(|n| format!("{},{}", num(n.x), num(n.y))).collect();
                    write!(out, " [{}]", nodes.join(" ")).unwrap();
                }
            }
            writeln!(out).unwrap();
        }
    }
}

fn glyph_name(font: &FontRef, gid: GlyphId) -> String {
    font.glyph_names().get(gid).map_or_else(|| format!("gid{}", gid.to_u32()), |n| n.as_str().to_string())
}

/// A static font's `glyf` points and `hmtx` advances, glyph by glyph; returns `a`'s advance.
fn describe_static(out: &mut String, bytes: &[u8]) -> Vec<(String, u16)> {
    let font = FontRef::new(bytes).unwrap();
    let (loca, glyf, hmtx) = (font.loca(None).unwrap(), font.glyf().unwrap(), font.hmtx().unwrap());
    let count = font.maxp().unwrap().num_glyphs();
    let mut a = Vec::new();
    for gid in (0..u32::from(count)).map(GlyphId::new) {
        let name = glyph_name(&font, gid);
        let advance = hmtx.advance(gid).unwrap();
        write!(out, "{name} {advance}:").unwrap();
        match loca.get_glyf(gid, &glyf).unwrap() {
            Some(GlyfGlyph::Simple(g)) => {
                let points: Vec<String> = g.points().map(|p| format!("{},{}", p.x, p.y)).collect();
                write!(out, " {}", points.join(" ")).unwrap();
            }
            Some(GlyfGlyph::Composite(_)) => write!(out, " composite").unwrap(),
            None => {}
        }
        writeln!(out).unwrap();
        if name == "a" {
            a.push((name, advance));
        }
    }
    a
}

/// What the variable font holds that the checks read.
struct Variable {
    axes: Vec<String>,
    instances: Vec<String>,
    substitutions: Vec<(String, String)>,
    /// `a`'s advance at each location drawn.
    a_advances: Vec<String>,
}

/// Collects the points a glyph draws, rounded to 1/100 unit.
#[derive(Default)]
struct Points(Vec<String>);

impl skrifa::outline::OutlinePen for Points {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(format!("M{},{}", num(x.into()), num(y.into())));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(format!("{},{}", num(x.into()), num(y.into())));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.push(format!("q{},{} {},{}", num(cx0.into()), num(cy0.into()), num(x.into()), num(y.into())));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let p = [cx0, cy0, cx1, cy1, x, y].map(|v| num(v.into()));
        self.0.push(format!("c{}", p.join(",")));
    }
    fn close(&mut self) {
        self.0.push("Z".into());
    }
}

/// The variable font's `fvar`, `avar`, its outlines (`glyf` with `gvar`) and advances at four
/// locations, and its feature variations.
fn describe_variable(out: &mut String, bytes: &[u8]) -> Variable {
    let font = FontRef::new(bytes).unwrap();
    let fvar = font.fvar().unwrap();
    let axes: Vec<String> = fvar
        .axes()
        .unwrap()
        .iter()
        .map(|a| format!("{} {} {} {}", a.axis_tag(), a.min_value().to_f64(), a.default_value().to_f64(), a.max_value().to_f64()))
        .collect();
    writeln!(out, "fvar axes {axes:?}").unwrap();
    let mut instances = Vec::new();
    for record in fvar.instances().unwrap().iter() {
        let record = record.unwrap();
        let name = font.localized_strings(record.subfamily_name_id).english_or_first().map(|n| n.to_string()).unwrap_or_default();
        let coords: Vec<f64> = record.coordinates.iter().map(|c| c.get().to_f64()).collect();
        writeln!(out, "fvar instance {name} {coords:?}").unwrap();
        instances.push(name);
    }
    match font.avar() {
        Ok(avar) => {
            for (i, map) in avar.axis_segment_maps().iter().enumerate() {
                let map = map.unwrap();
                let pairs: Vec<String> =
                    map.axis_value_maps().iter().map(|m| format!("{}→{}", m.from_coordinate().to_f32(), m.to_coordinate().to_f32())).collect();
                writeln!(out, "avar axis {i}: {}", pairs.join(" ")).unwrap();
            }
        }
        Err(_) => writeln!(out, "avar none").unwrap(),
    }
    let locations: [&[(&str, f32)]; 4] = [&[("wght", 100.0)], &[("wght", 300.0)], &[("wght", 900.0)], &[("wght", 100.0), ("CNTR", 100.0)]];
    let mut a_advances = Vec::new();
    let outlines = font.outline_glyphs();
    let count = font.maxp().unwrap().num_glyphs();
    for settings in locations {
        let location = font.axes().location(settings.iter().copied());
        let metrics = font.glyph_metrics(skrifa::instance::Size::unscaled(), &location);
        writeln!(out, "## at {settings:?} (normalized {:?})", location.coords().iter().map(|c| c.to_f32()).collect::<Vec<_>>()).unwrap();
        for gid in (0..u32::from(count)).map(GlyphId::new) {
            let mut pen = Points::default();
            let glyph = outlines.get(gid).unwrap();
            glyph.draw(skrifa::outline::DrawSettings::unhinted(skrifa::instance::Size::unscaled(), &location), &mut pen).unwrap();
            let advance = metrics.advance_width(gid).map_or_else(|| "?".into(), |w| num(w.into()));
            let name = glyph_name(&font, gid);
            writeln!(out, "{name} {advance}: {}", pen.0.join(" ")).unwrap();
            if name == "a" {
                a_advances.push(advance);
            }
        }
    }
    let substitutions = describe_feature_variations(out, &font);
    Variable { axes, instances, substitutions, a_advances }
}

/// Each `GSUB` feature variation: its condition set, and the single substitutions of the lookups
/// its alternate features use, by glyph name.
fn describe_feature_variations(out: &mut String, font: &FontRef) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let Ok(gsub) = font.gsub() else {
        writeln!(out, "GSUB none").unwrap();
        return pairs;
    };
    let tags: Vec<String> = gsub.feature_list().unwrap().feature_records().iter().map(|r| r.feature_tag().to_string()).collect();
    writeln!(out, "GSUB features {tags:?}").unwrap();
    let Some(fv) = gsub.feature_variations().transpose().unwrap() else {
        writeln!(out, "feature variations none").unwrap();
        return pairs;
    };
    let lookups = gsub.lookup_list().unwrap();
    for record in fv.feature_variation_records() {
        let set = record.condition_set(fv.offset_data()).transpose().unwrap().unwrap();
        let conditions: Vec<String> = set
            .conditions()
            .iter()
            .map(|c| match c.unwrap() {
                Condition::Format1AxisRange(r) => {
                    format!("axis {} {}..{}", r.axis_index(), r.filter_range_min_value().to_f32(), r.filter_range_max_value().to_f32())
                }
                _ => "another condition".into(),
            })
            .collect();
        writeln!(out, "condition set {conditions:?}").unwrap();
        let subst = record.feature_table_substitution(fv.offset_data()).transpose().unwrap().unwrap();
        for s in subst.substitutions() {
            let feature = s.alternate_feature(subst.offset_data()).unwrap();
            for index in feature.lookup_list_indices() {
                let lookup = lookups.lookups().get(usize::from(index.get())).unwrap();
                let SubstitutionSubtables::Single(tables) = lookup.subtables().unwrap() else {
                    writeln!(out, "  lookup {} is not a single substitution", index.get()).unwrap();
                    continue;
                };
                for table in tables.iter() {
                    let swaps: Vec<(GlyphId, GlyphId)> = match table.unwrap() {
                        SingleSubst::Format1(t) => t
                            .coverage()
                            .unwrap()
                            .iter()
                            .map(|g| (GlyphId::from(g), GlyphId::new((i32::from(g.to_u16()) + i32::from(t.delta_glyph_id())) as u32 & 0xFFFF)))
                            .collect(),
                        SingleSubst::Format2(t) => t
                            .coverage()
                            .unwrap()
                            .iter()
                            .zip(t.substitute_glyph_ids())
                            .map(|(g, b)| (GlyphId::from(g), GlyphId::from(b.get())))
                            .collect(),
                    };
                    for (from, to) in swaps {
                        let pair = (glyph_name(font, from), glyph_name(font, to));
                        writeln!(out, "  feature {} lookup {}: {} → {}", s.feature_index(), index.get(), pair.0, pair.1).unwrap();
                        pairs.push(pair);
                    }
                }
            }
        }
    }
    pairs
}

#[test]
fn refusals_leave_the_font_unchanged() {
    let (mut s, black, _) = nine_sans();
    let message = refused(&mut s, "font.axes.add", json!({"name": "Heaviness", "tag": "wght"}));
    assert!(message.contains("wght"), "{message}");
    let message = refused(&mut s, "layers.addIntermediate", json!({"glyph": "a", "location": {"wght": 2000}}));
    assert!(message.contains("range") || message.contains("outside"), "{message}");
    refused(&mut s, "font.axes.reorder", json!({"order": [0, 0]}));
    refused(&mut s, "font.master.setAxisLocation", json!({"masters": ["Thin"], "location": {"wght": f64::MAX}}));
    // Moving the first mapping point past the others breaks the order.
    refused(&mut s, "axisMappings.setPoint", json!({"axis": "wght", "index": 0, "external": 5000}));
    // An extra contour in Black's `b` makes the masters incompatible: Instance as Master and the
    // variable export refuse.
    rect(&mut s, "b", &black, 300.0, 0.0, 20.0, 20.0);
    refused(&mut s, "font.instance.toMaster", json!({"instance": "Regular"}));
    let message = refused(&mut s, "file.exportVariable", json!({"timestamp": 0}));
    assert!(message.contains('b'), "the refusal names the glyph: {message}");
}

// ---------- hostile input ----------

/// How long one command may take on a hostile font in a debug build.
const PATIENCE: Duration = Duration::from_secs(30);

/// A font as a file could hold it, set up without the commands' checks: glyph `a` alone, drawn
/// as one rectangle on every master, on `axes` axes with `masters` masters along the first.
fn hostile(axes: usize, masters: usize, extra: impl FnOnce(&mut Font)) -> Session {
    built(axes, masters, extra).unwrap()
}

/// [`hostile`], or the model's refusal of what `extra` did: the check every edit and every file
/// reader runs.
fn built(axes: usize, masters: usize, extra: impl FnOnce(&mut Font)) -> Result<Session, EngineError> {
    let mut s = Session::with_document();
    s.edit("hostile", |font| {
        font.glyphs.retain(|g| g.name == "a");
        *font.axes.edit() = (0..axes).map(|i| Axis { name: format!("Axis {i}"), tag: format!("X{i:03}"), ..Default::default() }).collect();
        let first = font.masters[0].clone();
        let list = Arc::make_mut(&mut font.masters);
        list.clear();
        for i in 0..masters {
            let mut m = first.clone();
            if i > 0 {
                m.id = format!("h{i}");
            }
            m.name = format!("M{i}");
            m.location = font.axes.at((0..axes).map(|a| if a == 0 { i as f64 * 10.0 } else { 0.0 }));
            list.push(m);
        }
        let ids: Vec<String> = list.iter().map(|m| m.id.clone()).collect();
        let mut g = font.glyphs.get_mut("a").unwrap();
        g.layers = ids
            .iter()
            .map(|id| {
                let mut l = Layer::new(id.as_str(), 500.0);
                l.shapes.push(Shape::Path(ModelPath::rect(50.0, 0.0, 450.0, 700.0)));
                l
            })
            .collect();
        drop(g);
        extra(font);
        Ok(())
    })?;
    Ok(s)
}

/// Probes the font `built` gave, or checks that the model refused it with a message.
fn probe_or_refused(what: &str, built: Result<Session, EngineError>) {
    match built {
        Ok(mut s) => probe(what, &mut s),
        Err(EngineError::Internal(m)) => panic!("{what}: failed unexpectedly: {m}"),
        Err(e) => assert!(!e.to_string().is_empty(), "{what}"),
    }
}

/// Runs the M9 commands on a hostile font: each answers with a result or a message within
/// [`PATIENCE`], and a refusal leaves the font as it was. A command that changed the font is
/// undone, so the next one sees the same input.
fn probe(what: &str, s: &mut Session) {
    let first_axis = s.font().unwrap().axes.first().map_or_else(|| "wght".to_string(), |a| a.tag.clone());
    let probes = [
        ("interpolation.describeDesignspace", json!({})),
        ("interpolation.checkCompatibility", json!({})),
        ("interpolation.interpolateGlyph", json!({"glyph": "a", "location": {first_axis.as_str(): 5}})),
        ("font.instance.placement", json!({})),
        ("font.instance.list", json!({})),
        ("preview.render", json!({"glyphs": ["a"], "size": 32})),
        ("preview.render", json!({"glyphs": ["a"], "size": 32, "location": {first_axis.as_str(): 5}})),
        ("layers.addIntermediate", json!({"glyph": "a", "location": {first_axis.as_str(): 5}})),
        ("layers.setAlternate", json!({"glyph": "a", "ranges": {first_axis.as_str(): {"min": 5}}, "allMasters": true})),
        ("axisMappings.addPoint", json!({"axis": first_axis, "internal": 5})),
        ("font.axes.add", json!({"name": "Extra", "tag": "EXTR"})),
        ("font.master.add", json!({"name": "Extra"})),
        ("font.instance.add", json!({"styleName": "Extra"})),
        ("file.exportStatic", json!({"timestamp": 0})),
        ("file.exportVariable", json!({"timestamp": 0})),
    ];
    for (id, p) in probes {
        let before = font_arc(s);
        let start = Instant::now();
        let result = s.execute(id, &p);
        let took = start.elapsed();
        assert!(took < PATIENCE, "{what}: {id} {p} took {took:?}");
        match result {
            Err(EngineError::Internal(m)) => panic!("{what}: {id} {p} failed unexpectedly: {m}"),
            Err(_) => assert!(Arc::ptr_eq(&before, &font_arc(s)), "{what}: {id} {p} was refused but changed the font"),
            Ok(_) if !Arc::ptr_eq(&before, &font_arc(s)) => {
                run(s, "edit.undo", json!({}));
            }
            Ok(_) => {}
        }
    }
}

#[test]
fn sixty_five_axes() {
    probe("65 axes", &mut hostile(65, 2, |_| {}));
    // Commands stop at 64.
    let mut s = hostile(64, 2, |_| {});
    let message = refused(&mut s, "font.axes.add", json!({"name": "Extra", "tag": "EXTR"}));
    assert!(message.contains("64"), "{message}");
}

#[test]
fn two_thousand_masters() {
    probe("2,000 masters", &mut hostile(1, 2_000, |_| {}));
}

/// An Axis Mappings value for the first axis with `points` points, written as a file would.
fn mappings(font: &mut Font, points: impl Iterator<Item = (f64, f64)>) {
    let mut inner = Dict::new();
    for (external, internal) in points {
        inner.insert(format!("{external}"), PValue::String(Str::new(format!("{internal}").as_str())));
    }
    let mut d = Dict::new();
    d.insert("X000", PValue::Dict(inner));
    Arc::make_mut(&mut font.info).params.0.push(Param::new("Axis Mappings", PValue::Dict(d)));
}

#[test]
fn a_hundred_thousand_mapping_points() {
    probe("100,000 mapping points", &mut hostile(1, 2, |f| mappings(f, (0..100_000).map(|i| (f64::from(i), f64::from(i) / 10_000.0)))));
    probe("mapping out of order", &mut hostile(1, 2, |f| mappings(f, [(0.0, 0.0), (5.0, 10.0), (10.0, 2.0)].into_iter())));
}

#[test]
fn nan_and_infinite_coordinates() {
    probe_or_refused("NaN master", built(1, 2, |f| Arc::make_mut(&mut f.masters)[1].location = PerAxis::as_read(vec![f64::NAN])));
    probe_or_refused("infinite master", built(1, 2, |f| Arc::make_mut(&mut f.masters)[1].location = PerAxis::as_read(vec![f64::INFINITY])));
    probe_or_refused(
        "NaN instance",
        built(1, 2, |f| {
            Arc::make_mut(&mut f.instances).push(Instance { name: "Odd".into(), location: PerAxis::as_read(vec![f64::NAN]), ..Default::default() })
        }),
    );
    for (what, coordinate) in [("NaN layer", f64::NAN), ("infinite layer", f64::NEG_INFINITY), ("far layer", 900_000.0), ("huge layer", 1e300)] {
        probe_or_refused(
            what,
            built(1, 2, |f| {
                let mut g = f.glyphs.get_mut("a").unwrap();
                let mut brace = g.layers[0].clone();
                brace.id = "brace".into();
                brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(coordinate)]);
                g.layers.push(brace);
            }),
        );
    }
    probe_or_refused(
        "NaN range",
        built(1, 2, |f| {
            let mut g = f.glyphs.get_mut("a").unwrap();
            let mut alt = g.layers[0].clone();
            alt.id = "alt".into();
            alt.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(f64::NAN), max: Some(f64::INFINITY) }]);
            g.layers.push(alt);
        }),
    );
}

#[test]
fn ten_thousand_overlapping_alternate_ranges() {
    let mut s = hostile(1, 2, |f| {
        let mut g = f.glyphs.get_mut("a").unwrap();
        let masters: Vec<Layer> = g.layers.clone();
        for i in 0..10_000 {
            let mut alt = masters[i % 2].clone();
            alt.id = format!("alt{i}");
            alt.info.attrs.axis_rules =
                PerAxis::as_read(vec![AxisRule { min: Some(f64::from(i as u32 % 7)), max: Some(8.0 + f64::from(i as u32 % 5)) }]);
            g.layers.push(alt);
        }
    });
    probe("10,000 overlapping alternate ranges", &mut s);
    // A condition naming far more axes than the font has.
    let built = built(1, 2, |f| {
        let mut g = f.glyphs.get_mut("a").unwrap();
        let mut alt = g.layers[0].clone();
        alt.id = "alt".into();
        alt.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(1.0), max: None }; 1_000]);
        g.layers.push(alt);
    });
    probe_or_refused("a condition with 1,000 axes", built);
}

#[test]
fn sixty_five_thousand_instances() {
    let mut s = hostile(1, 2, |f| {
        *Arc::make_mut(&mut f.instances) = (0..65_535)
            .map(|i| Instance { name: format!("I{i}"), location: PerAxis::as_read(vec![f64::from(i % 11)]), ..Default::default() })
            .collect();
    });
    probe("65,535 instances", &mut s);
}
