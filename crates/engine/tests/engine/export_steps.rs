//! The engine's export stage: PreFilter, Filter, Scale to UPM and Export Folder parameters, as
//! File › Export and `font.compile` run them (`engine/src/export_steps.rs`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::Value as PValue;
use glyphcraft_engine::model::{
    Alignment, Anchor, Component, ComponentInfo, ComponentInfoBox, Instance, Node, NodeKind, Param, Params, Path as Contour, Shape,
};
use serde_json::{Value, json};
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::Glyph as GlyfGlyph;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn text(value: &str) -> PValue {
    PValue::String(value.into())
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-export-steps-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A new font: `A` a rectangle from x 100 to 500, `O` one from 50 to 550, `B` a composite of `A`
/// placed as it is.
fn font() -> Session {
    let mut s = Session::with_document();
    let rect = |x0: f64, x1: f64| json!([{"x": x0, "y": 0}, {"x": x1, "y": 0}, {"x": x1, "y": 700}, {"x": x0, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 500.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "O", "nodes": rect(50.0, 550.0)}));
    s.edit("composite", |font| {
        let mut c = Component::new("A", 0.0, 0.0);
        c.info = ComponentInfoBox::new(ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
        font.glyph_mut("B")?.layers[0].shapes.push(Shape::Component(c));
        Ok(())
    })
    .unwrap();
    s
}

/// Adds a static instance at the only master with these parameters.
fn add_instance(s: &mut Session, name: &str, params: Vec<(&str, PValue)>) {
    s.edit("instance", |font| {
        let params = Params(params.into_iter().map(|(k, v)| Param::new(k, v)).collect());
        Arc::make_mut(&mut font.instances).push(Instance { name: name.into(), params, ..Default::default() });
        Ok(())
    })
    .unwrap();
}

/// Adds a parameter to the font (`master: false`) or to its master.
fn add_param(s: &mut Session, master: bool, name: &str, value: PValue) {
    s.edit("parameter", |font| {
        let param = Param::new(name, value);
        if master {
            Arc::make_mut(&mut font.masters)[0].params.0.push(param);
        } else {
            Arc::make_mut(&mut font.info).params.0.push(param);
        }
        Ok(())
    })
    .unwrap();
}

/// The fonts of an in-memory `file.exportStatic`, by instance name, and the result.
fn export(s: &mut Session, params: Value) -> (Vec<(String, Vec<u8>)>, Value) {
    let out = run(s, "file.exportStatic", params);
    let fonts = out["fonts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let data = base64::engine::general_purpose::STANDARD.decode(f["files"][0]["dataBase64"].as_str().unwrap()).unwrap();
            (f["instance"].as_str().unwrap().to_string(), data)
        })
        .collect();
    (fonts, out)
}

/// What a glyph's drawing holds: the smallest and largest x, and how many cubic curves.
#[derive(Default)]
struct Probe {
    x_min: f32,
    x_max: f32,
    curves: usize,
    quads: usize,
    points: usize,
}

impl Probe {
    fn at(&mut self, x: f32) {
        if self.points == 0 || x < self.x_min {
            self.x_min = x;
        }
        if self.points == 0 || x > self.x_max {
            self.x_max = x;
        }
        self.points += 1;
    }
}

impl skrifa::outline::OutlinePen for Probe {
    fn move_to(&mut self, x: f32, _: f32) {
        self.at(x);
    }
    fn line_to(&mut self, x: f32, _: f32) {
        self.at(x);
    }
    fn quad_to(&mut self, _: f32, _: f32, x: f32, _: f32) {
        self.quads += 1;
        self.at(x);
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, _: f32) {
        self.curves += 1;
        self.at(x);
    }
    fn close(&mut self) {}
}

fn probe(bytes: &[u8], c: char) -> Probe {
    let font = skrifa::FontRef::new(bytes).unwrap();
    let glyph = font.outline_glyphs().get(font.charmap().map(c).unwrap()).unwrap();
    let mut pen = Probe::default();
    let settings = skrifa::outline::DrawSettings::unhinted(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default());
    glyph.draw(settings, &mut pen).unwrap();
    pen
}

/// [`probe`] of a variable font at `wght`.
fn probe_at(bytes: &[u8], c: char, wght: f32) -> Probe {
    let font = skrifa::FontRef::new(bytes).unwrap();
    let glyph = font.outline_glyphs().get(font.charmap().map(c).unwrap()).unwrap();
    let mut pen = Probe::default();
    let location = font.axes().location([("wght", wght)]);
    glyph.draw(skrifa::outline::DrawSettings::unhinted(skrifa::instance::Size::unscaled(), &location), &mut pen).unwrap();
    pen
}

/// Whether glyph `c` of a TrueType font is stored as a composite.
fn is_composite(bytes: &[u8], c: char) -> bool {
    let font = skrifa::FontRef::new(bytes).unwrap();
    let (loca, glyf) = (font.loca(None).unwrap(), font.glyf().unwrap());
    matches!(loca.get_glyf(font.charmap().map(c).unwrap(), &glyf).unwrap(), Some(GlyfGlyph::Composite(_)))
}

fn instance<'a>(fonts: &'a [(String, Vec<u8>)], name: &str) -> &'a [u8] {
    &fonts.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no font for {name}")).1
}

/// `filter.customParameter.preFilter`: a PreFilter moves the master's points while composites stay
/// composites.
#[test]
fn a_prefilter_moves_points_before_decomposition() {
    let mut s = font();
    add_param(&mut s, false, "PreFilter", text("Transformations;OffsetX:100;include:A"));
    let (fonts, out) = export(&mut s, json!({"timestamp": 0}));
    assert_eq!(out["warnings"], json!([]), "{out}");
    let bytes = &fonts[0].1;
    assert_eq!(probe(bytes, 'A').x_min, 200.0, "A moved by the PreFilter");
    assert_eq!(probe(bytes, 'O').x_min, 50.0, "O is not included");
    assert!(is_composite(bytes, 'B'), "PreFilter runs with components in place");
    // The document itself is untouched.
    let a = s.font().unwrap().glyph("A").unwrap().layers[0].clone();
    assert!(matches!(&a.shapes[0], Shape::Path(p) if p.nodes[0].x == 100.0));
}

/// A PreFilter on every glyph moves a composite with its base once, and a component's lock does
/// not keep a filter from moving it.
#[test]
fn a_prefilter_transforms_composites_once_and_locked_components_too() {
    let mut s = font();
    add_param(&mut s, false, "PreFilter", text("Transformations;OffsetX:100"));
    let (fonts, out) = export(&mut s, json!({"timestamp": 0}));
    assert_eq!(out["warnings"], json!([]), "{out}");
    assert_eq!((probe(&fonts[0].1, 'A').x_min, probe(&fonts[0].1, 'B').x_min), (200.0, 200.0));

    let mut s = font();
    s.edit("lock", |font| {
        if let Some(Shape::Component(c)) = font.glyph_mut("B")?.layers[0].shapes.first_mut() {
            c.info.locked = true;
        }
        Ok(())
    })
    .unwrap();
    add_param(&mut s, false, "PreFilter", text("Transformations;OffsetX:100;include:B"));
    let (fonts, _) = export(&mut s, json!({"timestamp": 0}));
    assert_eq!((probe(&fonts[0].1, 'A').x_min, probe(&fonts[0].1, 'B').x_min), (100.0, 200.0));
}

/// Decompose Glyph leaves a locked component in place; an export decomposes it like any other, as a Filter needs.
#[test]
fn an_export_decomposes_a_locked_component() {
    let mut s = font();
    run(&mut s, "component.lock", json!({"glyph": "B", "components": [0]}));
    add_instance(&mut s, "Regular", vec![("Filter", text("Transformations;OffsetX:7;include:B"))]);
    let (fonts, out) = export(&mut s, json!({"timestamp": 0}));
    assert_eq!(out["warnings"], json!([]), "{out}");
    let bytes = instance(&fonts, "Regular");
    assert!(!is_composite(bytes, 'B'));
    assert_eq!((probe(bytes, 'A').x_min, probe(bytes, 'B').x_min), (100.0, 107.0));
}

/// Remove Overlap leaves a glyph alone in which a locked path would change; an export merges it like any other.
#[test]
fn an_export_merges_a_locked_path() {
    let mut s = font();
    let bar = json!([{"x": 400, "y": 200}, {"x": 800, "y": 200}, {"x": 800, "y": 300}, {"x": 400, "y": 300}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": bar}));
    run(&mut s, "path.lockPath", json!({"glyph": "A", "shapes": [1]}));
    for (at, filter) in [Vec::new(), vec![("Filter", text("RemoveOverlap"))]].into_iter().enumerate() {
        let (name, overlap) = (format!("I{at}"), filter.is_empty());
        add_instance(&mut s, &name, filter);
        let (fonts, _) = export(&mut s, json!({"timestamp": 0, "removeOverlap": overlap}));
        let bytes = instance(&fonts, &name);
        let font = skrifa::FontRef::new(bytes).unwrap();
        let glyph = font.loca(None).unwrap().get_glyf(font.charmap().map('A').unwrap(), &font.glyf().unwrap()).unwrap();
        let Some(GlyfGlyph::Simple(glyph)) = glyph else { panic!("{name}: A is no simple glyph") };
        assert_eq!(glyph.end_pts_of_contours().len(), 1, "{name}");
    }
}

/// `filter.customParameter.transformations`, `.includeExclude`, `.syntax`: an instance's Filter
/// strings run in order, each on the glyphs it includes.
#[test]
fn transformations_filters_honour_include_and_exclude() {
    let mut s = font();
    add_instance(
        &mut s,
        "Regular",
        vec![("Filter", text("Transformations; OffsetX: 50; include: A")), ("Filter", text("Transformations;OffsetX:7;exclude:A,B"))],
    );
    let (fonts, out) = export(&mut s, json!({"timestamp": 0}));
    assert_eq!(out["warnings"], json!([]), "{out}");
    let bytes = instance(&fonts, "Regular");
    assert_eq!(probe(bytes, 'A').x_min, 150.0);
    assert_eq!(probe(bytes, 'O').x_min, 57.0);
    // B was decomposed before the filters ran and is in neither filter.
    assert_eq!(probe(bytes, 'B').x_min, 100.0);
}

/// `Filter` on a master: every export of that master gets it, after the font's own.
#[test]
fn a_filter_on_a_master_reaches_every_export_of_it() {
    let mut s = font();
    add_param(&mut s, false, "Filter", text("Transformations;OffsetX:1;include:A"));
    add_param(&mut s, true, "Filter", text("Transformations;OffsetX:30;include:A"));
    add_instance(&mut s, "Regular", vec![]);
    add_instance(&mut s, "Text", vec![("Filter", text("Transformations;OffsetX:5;include:A"))]);
    let (fonts, _) = export(&mut s, json!({"timestamp": 0}));
    assert_eq!(probe(instance(&fonts, "Regular"), 'A').x_min, 131.0);
    assert_eq!(probe(instance(&fonts, "Text"), 'A').x_min, 136.0);
}

/// `filter.customParameter.addExtremes`, `extremes.addedAtExportByFilter`,
/// `path.addExtremes.parameterName`: AddExtremes adds the extreme points in the exported font only.
#[test]
fn add_extremes_at_export() {
    let mut s = font();
    s.edit("arch", |font| {
        let n = |x: f64, y: f64, kind: NodeKind| Node::new(x, y, kind);
        let arch = glyphcraft_engine::model::Path::new(
            true,
            vec![n(0.0, 0.0, NodeKind::Line), n(0.0, 400.0, NodeKind::OffCurve), n(400.0, 400.0, NodeKind::OffCurve), n(400.0, 0.0, NodeKind::Curve)],
        );
        font.glyph_mut("o")?.layers[0].shapes.push(Shape::Path(arch));
        Ok(())
    })
    .unwrap();
    let curves = |s: &mut Session| {
        let (fonts, out) = export(s, json!({"timestamp": 0, "outlines": "cff", "removeOverlap": false}));
        assert_eq!(out["warnings"], json!([]), "{out}");
        probe(&fonts[0].1, 'o').curves
    };
    assert_eq!(curves(&mut s), 1);
    add_param(&mut s, false, "Filter", text("AddExtremes"));
    assert_eq!(curves(&mut s), 2, "the curve is split at its top");
    let o = &s.font().unwrap().glyph("o").unwrap().layers[0];
    assert!(matches!(&o.shapes[0], Shape::Path(p) if p.nodes.len() == 4), "the source keeps its nodes");
}

/// `filter.customParameter.extrudeUndocumented`: an Extrude Filter is not used, with a warning,
/// and changes nothing; so is a built-in filter's string that cannot be read and a Scale to UPM
/// that is not a number.
#[test]
fn extrude_and_unreadable_parameters_are_refused_with_a_warning() {
    let mut s = font();
    add_param(&mut s, false, "Filter", text("Extrude;10;45"));
    add_param(&mut s, false, "Filter", text("RoundCorner; 20; include:A; exclude:O"));
    add_param(&mut s, false, "Scale to UPM", text("big"));
    let (fonts, out) = export(&mut s, json!({"timestamp": 0}));
    let warnings = out["warnings"].to_string();
    assert!(warnings.contains("Extrude") && warnings.contains("RoundCorner") && warnings.contains("Scale to UPM"), "{warnings}");
    let bytes = &fonts[0].1;
    assert_eq!(probe(bytes, 'A').x_min, 100.0);
    assert!(is_composite(bytes, 'B'), "no usable Filter, so nothing is decomposed");
}

/// `Filter`, `filter.customParameter.filter`: a Filter decomposes every composite first, so a
/// TrueType export has none, and the component's outline is filtered once.
#[test]
fn a_filter_decomposes_composites_in_a_truetype_export() {
    let mut s = font();
    s.edit("lock", |font| {
        font.glyph_mut("A")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    add_instance(&mut s, "Regular", vec![("Filter", text("Transformations;OffsetX:10"))]);
    let (fonts, out) = export(&mut s, json!({"timestamp": 0}));
    assert_eq!(out["warnings"], json!([]), "{out}");
    let bytes = instance(&fonts, "Regular");
    assert!(!is_composite(bytes, 'B'));
    assert_eq!(probe(bytes, 'A').x_min, 110.0, "a locked glyph is filtered at export");
    assert_eq!(probe(bytes, 'B').x_min, 110.0, "B is A's outline moved once");
    // The same build through the compile command.
    let built = run(&mut s, "font.compile", json!({"timestamp": 0}));
    assert_eq!(built["fonts"].as_array().unwrap().len(), 1);
}

fn names(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        entries.flatten().flat_map(|e| if e.path().is_dir() { walk(&e.path()) } else { vec![e.path()] }).collect()
    }
    let mut out: Vec<String> = walk(dir).iter().map(|p| p.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/")).collect();
    out.sort();
    out
}

/// `export.instanceExportFolder`: nested folders, `..` out of the destination (named in the
/// warnings) where the session allows it, and an absolute path refused for that instance.
#[test]
fn export_folder_places_each_instance_and_refuses_an_absolute_path() {
    let dir = temp("folder");
    let dest = dir.join("out");
    let mut s = font();
    add_instance(&mut s, "Regular", vec![("Export Folder", text("../Trial Versions"))]);
    add_instance(&mut s, "Web", vec![("Export Folder", text("web/fonts/"))]);
    add_instance(&mut s, "Plain", vec![]);
    add_instance(&mut s, "Bad", vec![("Export Folder", text("/tmp/elsewhere"))]);

    let plan = run(&mut s, "font.compilePlan", json!({"destination": dest, "sections": ["outputs"]}));
    let planned: Vec<&str> = plan["outputs"].as_array().unwrap().iter().map(|o| o["files"][0]["name"].as_str().unwrap()).collect();
    assert_eq!(planned, ["web/fonts/Untitled-Web.ttf", "Untitled-Plain.ttf"]);

    // Outside the desktop app, a font whose Export Folder climbs out of the destination is skipped.
    let out = run(&mut s, "file.exportStatic", json!({"destination": dest, "timestamp": 0}));
    assert_eq!(names(&dir), ["out/Untitled-Plain.ttf", "out/web/fonts/Untitled-Web.ttf"]);
    assert_eq!(plan["skipped"], out["skipped"], "the plan skips what the export skips");
    // Fonts built in memory are written nowhere.
    let plan = run(&mut s, "font.compilePlan", json!({"sections": ["outputs"]}));
    assert_eq!(plan["outputs"][0]["files"][0]["name"], "../Trial Versions/Untitled-Regular.ttf", "{plan}");
    let skipped = out["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 2, "{out}");
    assert_eq!(skipped[0]["instance"], "Regular");
    assert!(skipped[0]["reason"].as_str().unwrap().contains("outside the export destination"), "{out}");

    // `..` back into the destination stays inside it.
    let mut inside = font();
    add_instance(&mut inside, "Back", vec![("Export Folder", text("../out/back"))]);
    let out = run(&mut inside, "file.exportStatic", json!({"destination": dest, "timestamp": 0}));
    assert!(out["skipped"].as_array().unwrap().is_empty(), "{out}");
    assert!(names(&dir).contains(&"out/back/Untitled-Back.ttf".to_string()));

    std::fs::remove_dir_all(&dir).unwrap();
    s.set_export_outside(true);
    let plan = run(&mut s, "font.compilePlan", json!({"destination": dest, "sections": ["outputs"]}));
    assert_eq!((plan["outputs"].as_array().unwrap().len(), plan["skipped"].as_array().unwrap().len()), (3, 1), "{plan}");
    let out = run(&mut s, "file.exportStatic", json!({"destination": dest, "timestamp": 0}));
    assert_eq!(names(&dir), ["Trial Versions/Untitled-Regular.ttf", "out/Untitled-Plain.ttf", "out/web/fonts/Untitled-Web.ttf"]);
    let skipped = out["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{out}");
    assert_eq!(skipped[0]["instance"], "Bad");
    assert!(skipped[0]["reason"].as_str().unwrap().contains("absolute"), "{out}");
    let outside: Vec<&str> =
        out["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|w| w.contains("outside the export destination")).collect();
    assert_eq!(outside.len(), 1, "{out}");
    assert!(outside[0].contains("Untitled-Regular.ttf"), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The corpus source with a HatchOutlineFilter Filter parameter exports (skipped without the
/// corpus).
#[test]
#[ignore = "the corpus font's instance lies between masters and its glyph `A.ss01` has incompatible layers, so the instance cannot be interpolated"]
fn the_corpus_source_with_a_filter_parameter_exports() {
    let corpus = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let path = corpus.join("glyphssdk/GlyphsFileFormat/GlyphsFileFormatv3.glyphs");
    if !path.exists() {
        return;
    }
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let out = run(&mut s, "font.compile", json!({"timestamp": 0}));
    let warnings = out["warnings"].to_string();
    assert!(!warnings.contains("HatchOutlineFilter"), "{warnings}");
}

/// Linked sources are read once per export, not once per font built: a missing file is one
/// warning however many instances export.
#[test]
fn linked_sources_are_read_once_per_export() {
    let mut s = font();
    add_instance(&mut s, "Regular", vec![]);
    add_instance(&mut s, "Bold", vec![]);
    add_param(&mut s, false, "Import Font", text("Missing.glyphs"));
    let out = run(&mut s, "font.compile", json!({"timestamp": 0}));
    assert_eq!(out["fonts"].as_array().unwrap().len(), 2, "{out}");
    let missing = out["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|w| w.contains("Missing.glyphs")).count();
    assert_eq!(missing, 1, "{out}");
}

// ── filter modules named by Filter and PreFilter (M13.4) ──────────────────────────────────────────

fn returning_module(manifest: &str, output: &str) -> Vec<u8> {
    glyphcraft_plugins::fixtures::returning(manifest, output)
}

/// A filter module `Square` (named "Test Square", with an integer parameter `dx`) that turns any
/// layer into one square from 0 to 300.
fn square_module() -> Vec<u8> {
    let n = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
    let square = Shape::Path(Contour::new(true, vec![n(0.0, 0.0), n(300.0, 0.0), n(300.0, 300.0), n(0.0, 300.0)]));
    let output = json!({"shapes": [square], "log": ["squared"]});
    returning_module(&glyphcraft_plugins::wat::manifest("Square", "filter", r#"{"dx":{"type":"int"}}"#), &output.to_string())
}

/// [`font`] with the `Square` module installed in the session.
fn font_with_square() -> Session {
    let mut s = font();
    s.extensions_mut().registry.install_bytes(&square_module(), None).unwrap();
    s
}

fn export_error(s: &mut Session) -> String {
    match s.execute("file.exportStatic", &json!({"timestamp": 0})) {
        Ok(out) => panic!("the export should be refused: {out}"),
        Err(e) => e.to_string(),
    }
}

fn span(bytes: &[u8], c: char) -> (f32, f32) {
    let p = probe(bytes, c);
    (p.x_min, p.x_max)
}

/// `filter.customParameter.thirdParty`, `filter.menu.pluginFiltersListed`: a Filter string names
/// an installed filter module by id or by name, passes it its parameters, and runs it only on the
/// glyphs `include:` names; a PreFilter runs it before decomposition, so a composite shows its
/// component's new outline.
#[test]
fn filter_custom_parameter_third_party_a_module_filter_runs_only_on_included_glyphs() {
    let mut s = font_with_square();
    add_param(&mut s, false, "Filter", text("Square; dx:10; include:A,B"));
    let (fonts, out) = export(&mut s, json!({"timestamp": 0}));
    let bytes = &fonts[0].1;
    assert!(!out["warnings"].to_string().contains("Square"), "{out}");
    assert_eq!(span(bytes, 'A'), (0.0, 300.0));
    assert_eq!(span(bytes, 'B'), (0.0, 300.0), "B is decomposed first, then filtered");
    assert_eq!(span(bytes, 'O'), (50.0, 550.0), "O is not included");
    let a = &s.font().unwrap().glyph("A").unwrap().layers[0];
    assert!(matches!(&a.shapes[0], Shape::Path(p) if p.nodes[0].x == 100.0), "the source keeps its outline");

    // By the module's name, ASCII case ignored, as a PreFilter on A alone.
    let mut s = font_with_square();
    add_param(&mut s, false, "PreFilter", text("test square; include:A"));
    let (fonts, _) = export(&mut s, json!({"timestamp": 0}));
    let bytes = &fonts[0].1;
    assert_eq!(span(bytes, 'A'), (0.0, 300.0));
    assert_eq!(span(bytes, 'O'), (50.0, 550.0));
    assert!(is_composite(bytes, 'B'), "a PreFilter keeps the components");
    assert_eq!(span(bytes, 'B'), (0.0, 300.0), "B shows its component's new outline");
}

/// A name that is neither a built-in filter nor an installed module, a module that is turned off,
/// and modules in safe mode each refuse the export with a message naming them.
#[test]
fn filter_custom_parameter_third_party_an_unknown_or_unavailable_module_refuses_the_export() {
    let mut s = font();
    add_param(&mut s, false, "Filter", text("NoSuchFilter; 1"));
    let e = export_error(&mut s);
    assert!(e.contains("NoSuchFilter") && e.contains("neither a built-in filter nor an installed filter module"), "{e}");

    let mut s = font_with_square();
    add_param(&mut s, false, "Filter", text("Square"));
    s.extensions_mut().registry.set_enabled("Square", false).unwrap();
    let e = export_error(&mut s);
    assert!(e.contains("Square") && e.contains("turned off"), "{e}");

    s.extensions_mut().registry.set_enabled("Square", true).unwrap();
    s.extensions_mut().safe_mode = true;
    let e = export_error(&mut s);
    assert!(e.contains("Square") && e.contains("safe mode"), "{e}");
    s.extensions_mut().safe_mode = false;
    let (fonts, _) = export(&mut s, json!({"timestamp": 0}));
    assert_eq!(span(&fonts[0].1, 'A'), (0.0, 300.0));
}

/// Parameters a module cannot take, and a module that fails, are warnings, and that string changes
/// nothing.
#[test]
fn filter_custom_parameter_third_party_bad_parameters_and_a_failing_module_are_warnings() {
    let mut s = font_with_square();
    let failing = returning_module(&glyphcraft_plugins::wat::manifest("Broken", "filter", "{}"), r#"{"error":"cannot do this"}"#);
    s.extensions_mut().registry.install_bytes(&failing, None).unwrap();
    add_param(&mut s, false, "Filter", text("Square; size:3"));
    add_param(&mut s, false, "Filter", text("Broken; include:O"));
    let (fonts, out) = export(&mut s, json!({"timestamp": 0}));
    let warnings = out["warnings"].to_string();
    assert!(warnings.contains("no parameter `size`"), "{warnings}");
    assert!(warnings.contains("Broken") && warnings.contains("cannot do this") && warnings.contains("`O`"), "{warnings}");
    assert_eq!(span(&fonts[0].1, 'A'), (100.0, 500.0));
    assert_eq!(span(&fonts[0].1, 'O'), (50.0, 550.0));
}

/// The same module run from the Filter menu (`plugin.runFilter`) gives the same outline as at
/// export.
#[test]
fn filter_menu_plugin_filters_listed_a_module_gives_the_same_outline_from_the_menu_and_at_export() {
    let mut menu = font_with_square();
    run(&mut menu, "plugin.runFilter", json!({"id": "Square", "params": {"dx": 10}, "glyphs": ["A"]}));
    let (from_menu, _) = export(&mut menu, json!({"timestamp": 0}));

    let mut at_export = font_with_square();
    add_param(&mut at_export, false, "Filter", text("Square; dx:10; include:A"));
    let (exported, _) = export(&mut at_export, json!({"timestamp": 0}));

    let (a, b) = (probe(&from_menu[0].1, 'A'), probe(&exported[0].1, 'A'));
    assert_eq!((a.x_min, a.x_max, a.points, a.curves), (b.x_min, b.x_max, b.points, b.curves));
    assert_eq!(a.x_max, 300.0);
}

/// `variableFontSetting.wholeFontParameters`: a setting's Filter that changes the point structure
/// (RoundCorner) also runs on the intermediate layers, so the variable font builds. Thin (100) and
/// Black (900); `n` a rectangle 100 wide in Thin, 300 in Black and 260 in an intermediate layer at
/// 500; `m` a composite of `n` in every source, its intermediate layer's component drawn at 500.
#[test]
fn a_setting_filter_reaches_the_intermediate_layers_of_a_variable_font() {
    use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Layer, Master};
    let layer = |master: &str, id: &str, width: f64, shapes: Vec<Shape>| {
        let mut l = Layer::new(master, width);
        l.id = id.into();
        l.shapes = shapes;
        l
    };
    let rect = |x1: f64| Shape::Path(Contour::rect(0.0, 0.0, x1, 700.0));
    let component = || Shape::Component(Component::new("n", 0.0, 0.0));
    let mut f = Font::new("Brace Filter");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = f.masters[0].clone();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..template.clone() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..template },
    ]);
    let filter = Params(vec![Param::new("Filter", text("RoundCorner; 20"))]);
    f.instances = Arc::new(vec![Instance { name: "VF".into(), kind: Some("variable".into()), params: filter, ..Instance::default() }]);
    let mut brace = layer("thin", "n500", 600.0, vec![rect(260.0)]);
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    let mut composite_brace = layer("thin", "m500", 600.0, vec![component()]);
    composite_brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    let mut n = Glyph::new("n");
    n.unicodes = vec![0x6E];
    n.layers = vec![layer("thin", "thin", 500.0, vec![rect(100.0)]), layer("black", "black", 700.0, vec![rect(300.0)]), brace];
    let mut m = Glyph::new("m");
    m.unicodes = vec![0x6D];
    m.layers = vec![layer("thin", "thin", 500.0, vec![component()]), layer("black", "black", 700.0, vec![component()]), composite_brace];
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(n), Arc::new(m)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();

    let out = run(&mut s, "file.exportVariable", json!({"timestamp": 0}));
    let data = out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap();
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
    for c in ['n', 'm'] {
        let thin = probe_at(&bytes, c, 100.0);
        let middle = probe_at(&bytes, c, 500.0);
        assert!(thin.quads > 0, "`{c}`: the masters' corners are rounded");
        assert_eq!(middle.points, thin.points, "`{c}`: one point structure");
        // Interpolating the masters alone would give 200; the intermediate layer's 260 is kept.
        assert!((middle.x_max - 260.0).abs() < 0.5, "`{c}` at 500: {}", middle.x_max);
    }
}

#[test]
fn a_filter_keeps_the_origin_anchor_of_a_composites_base() {
    let mut s = font();
    s.edit("origin", |font| {
        font.glyph_mut("A")?.layers[0].anchors.push(Anchor::new("*origin", 30.0, 0.0));
        Ok(())
    })
    .unwrap();
    add_instance(&mut s, "Plain", vec![]);
    add_instance(&mut s, "Moved", vec![("Filter", text("Transformations;OffsetX:20;"))]);
    let (fonts, _) = export(&mut s, json!({"outlines": "truetype"}));
    for c in ['A', 'B'] {
        let (plain, moved) = (probe(instance(&fonts, "Plain"), c), probe(instance(&fonts, "Moved"), c));
        assert_eq!((plain.x_min, moved.x_min), (70.0, 90.0), "{c}: the drawing moves left by the anchor's x, then right by the filter's");
    }
}

/// Two masters, Thin (100) and Black (900), and a variable font setting for each entry of `settings` (its name, which
/// is also its file name, and its parameters). `H` is a rectangle 100 wide in Thin, 300 in Black and 260 in an
/// intermediate layer at 500, with advances 501, 700 and 640; the pair H H is kerned by -31 and -77.
fn variable_session(settings: Vec<(&str, Vec<(&str, PValue)>)>) -> Session {
    use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Layer, Master};
    let layer = |master: &str, id: &str, width: f64, x1: f64| {
        let mut l = Layer::new(master, width);
        l.id = id.into();
        l.shapes = vec![Shape::Path(Contour::rect(0.0, 0.0, x1, 700.0))];
        l
    };
    let mut f = Font::new("Setting");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = f.masters[0].clone();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..template.clone() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..template },
    ]);
    let mut brace = layer("thin", "h500", 640.0, 260.0);
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    let mut h = Glyph::new("H");
    h.unicodes = vec![0x48];
    h.layers = vec![layer("thin", "thin", 501.0, 100.0), layer("black", "black", 700.0, 300.0), brace];
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(h)]);
    let kerning = Arc::make_mut(&mut f.kerning);
    kerning.ltr.set("thin", "H", "H", -31.0);
    kerning.ltr.set("black", "H", "H", -77.0);
    let setting = |(name, params): (&str, Vec<(&str, PValue)>)| {
        let mut list: Vec<Param> = params.into_iter().map(|(k, v)| Param::new(k, v)).collect();
        list.push(Param::new("fileName", text(name)));
        Instance { name: name.into(), kind: Some("variable".into()), params: Params(list), exports: true, ..Instance::default() }
    };
    f.instances = Arc::new(settings.into_iter().map(setting).collect());
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

/// The fonts of an in-memory `file.exportVariable`, by setting name, and the result.
fn export_variable(s: &mut Session) -> (Vec<(String, Vec<u8>)>, Value) {
    let out = run(s, "file.exportVariable", json!({"timestamp": 0}));
    let fonts = out["fonts"].as_array().unwrap().iter().map(|f| {
        let data = f["files"][0]["dataBase64"].as_str().unwrap();
        (f["setting"].as_str().unwrap().to_string(), base64::engine::general_purpose::STANDARD.decode(data).unwrap())
    });
    (fonts.collect(), out)
}

fn units_per_em(bytes: &[u8]) -> u16 {
    skrifa::FontRef::new(bytes).unwrap().head().unwrap().units_per_em()
}

/// The advance of `H` at `wght`.
fn advance_at(bytes: &[u8], wght: f32) -> f32 {
    let font = skrifa::FontRef::new(bytes).unwrap();
    let location = font.axes().location([("wght", wght)]);
    font.glyph_metrics(skrifa::instance::Size::unscaled(), &location).advance_width(font.charmap().map('H').unwrap()).unwrap()
}

/// The warnings of a result that hold `part`.
fn warned(out: &Value, part: &str) -> usize {
    out["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains(part)).count()
}

/// `Scale to UPM` on a variable font setting scales every master, the intermediate layers and the kerning: the font is
/// the one a source scaled by hand gives. The font's own value applies to a setting without one, a master's to none.
#[test]
fn scale_to_upm_scales_a_variable_font_with_its_kerning() {
    let upm = |v: &str| vec![("Scale to UPM", text(v))];
    let mut s = variable_session(vec![("Scaled", upm("2048")), ("Plain", vec![])]);
    let (fonts, out) = export_variable(&mut s);
    let (big, plain) = (instance(&fonts, "Scaled"), instance(&fonts, "Plain"));
    assert_eq!((units_per_em(big), units_per_em(plain)), (2048, 1000), "{out}");
    for (wght, advance, right) in [(100.0, 1026.0, 205.0), (500.0, 1311.0, 532.0), (900.0, 1434.0, 614.0)] {
        assert!((advance_at(big, wght) - advance).abs() < 0.5, "advance at {wght}: {}", advance_at(big, wght));
        assert!((probe_at(big, 'H', wght).x_max - right).abs() < 0.5, "outline at {wght}: {}", probe_at(big, 'H', wght).x_max);
    }
    assert_eq!(probe_at(plain, 'H', 900.0).x_max, 300.0);

    let mut by_hand = variable_session(vec![("Scaled", upm("2048"))]);
    run(&mut by_hand, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 2048}));
    let (scaled, _) = export_variable(&mut by_hand);
    assert!(skrifa::FontRef::new(big).unwrap().gpos().is_ok(), "the pair is kerned");
    assert!(instance(&scaled, "Scaled") == big, "the same font as from the scaled source");

    add_param(&mut s, false, "Scale to UPM", text("500"));
    add_param(&mut s, true, "Scale to UPM", text("4096"));
    let (fonts, out) = export_variable(&mut s);
    assert_eq!((units_per_em(instance(&fonts, "Scaled")), units_per_em(instance(&fonts, "Plain"))), (2048, 500));
    assert_eq!(warned(&out, "the Scale to UPM parameter of the master Thin was not used"), 1, "{out}");
}

/// PreFilter runs before the scaling and Filter after it, as in a static font. A value that is no size is reported, and
/// a scaling past the coordinate limit refuses the export.
#[test]
fn scale_to_upm_runs_between_the_filters_of_a_variable_font() {
    let moved = |filter: &'static str| vec![("Scale to UPM", text("2000")), (filter, text("Transformations;OffsetX:10"))];
    let mut s = variable_session(vec![("Before", moved("PreFilter")), ("After", moved("Filter")), ("Bad", vec![("Scale to UPM", text("7"))])]);
    let (fonts, out) = export_variable(&mut s);
    assert_eq!(probe_at(instance(&fonts, "Before"), 'H', 100.0).x_max, 220.0);
    assert_eq!(probe_at(instance(&fonts, "After"), 'H', 100.0).x_max, 210.0);
    assert!((probe_at(instance(&fonts, "After"), 'H', 500.0).x_max - 530.0).abs() < 0.5, "the intermediate layer is scaled, then moved");
    assert_eq!((units_per_em(instance(&fonts, "Bad")), warned(&out, "Scale to UPM parameter was not used")), (1000, 1), "{out}");

    let mut s = variable_session(vec![("Huge", vec![("Scale to UPM", text("16384"))])]);
    s.edit("wide", |font| {
        font.glyph_mut("H")?.layers[1].width = 9_000.0;
        Ok(())
    })
    .unwrap();
    let e = s.execute("file.exportVariable", &json!({"timestamp": 0})).unwrap_err().to_string();
    assert!(e.contains("Huge cannot be scaled to 16384"), "{e}");
}

/// `filter.customParameter.autohinting`, `Autohint`: on a variable font setting both hint that variable font; the
/// string wins over the parameter, as on an instance, and one on the font hints nothing.
#[test]
fn autohinting_on_a_setting_hints_its_variable_font() {
    let flag = |on: bool| ("Autohint", PValue::Bool(on));
    let mut s = variable_session(vec![
        ("Parameter", vec![flag(true)]),
        ("Off", vec![flag(false)]),
        ("String", vec![flag(false), ("Filter", text("Autohinting"))]),
        ("None", vec![]),
    ]);
    add_param(&mut s, false, "Filter", text("Autohinting"));
    let (fonts, out) = export_variable(&mut s);
    let hinted = |name: &str| {
        let font = skrifa::FontRef::new(instance(&fonts, name)).unwrap();
        let glyph = font.loca(None).unwrap().get_glyf(font.charmap().map('H').unwrap(), &font.glyf().unwrap()).unwrap();
        let program = matches!(glyph, Some(GlyfGlyph::Simple(g)) if !g.instructions().is_empty());
        (font.table_data(skrifa::Tag::new(b"fpgm")).is_some(), program)
    };
    assert_eq!((hinted("Parameter"), hinted("String")), ((true, true), (true, true)), "{out}");
    assert_eq!((hinted("Off"), hinted("None")), ((false, false), (false, false)), "{out}");
}

/// `Filter`, `PreFilter`: a variable font runs those of its setting only; the font's and the masters' are named in one
/// warning for the whole export. The filters `font.compile` is given do not count as the font's.
#[test]
fn filters_of_the_font_and_its_masters_are_reported_by_a_variable_export() {
    const NOTE: &str = "parameters of the font and its masters were not run";
    let filter = || vec![("Filter", text("Transformations;OffsetX:10"))];
    let mut s = variable_session(vec![("One", filter()), ("Two", vec![])]);
    let (_, out) = export_variable(&mut s);
    assert_eq!(warned(&out, NOTE), 0, "{out}");
    let given = json!({"formats": ["variable"], "outlines": {"filters": ["Transformations;OffsetX:3"]}, "timestamp": 0});
    let out = run(&mut s, "font.compile", given.clone());
    assert_eq!(warned(&out, NOTE), 0, "{out}");

    add_param(&mut s, false, "Filter", text("Transformations;OffsetX:200"));
    add_param(&mut s, true, "PreFilter", text("Transformations;OffsetX:400"));
    let (fonts, out) = export_variable(&mut s);
    assert_eq!(warned(&out, NOTE), 1, "{out}");
    let right = |name: &str| probe_at(instance(&fonts, name), 'H', 100.0).x_max;
    assert_eq!((right("One"), right("Two")), (110.0, 100.0));
    let out = run(&mut s, "font.compile", given);
    assert_eq!(warned(&out, NOTE), 1, "{out}");
}

/// `export.instanceExportFolder`: a variable font setting's files go to its Export Folder, else the font's, under the
/// rules of a static instance; a one-file destination is written where it says.
#[test]
fn export_folder_places_each_variable_font() {
    let dir = temp("variable-folder");
    let dest = dir.join("out");
    let folder = |v: &str| vec![("Export Folder", text(v))];
    let mut s = variable_session(vec![("Deep", folder("Sub/VF")), ("Up", folder("../x")), ("Bad", folder("/tmp/elsewhere")), ("Plain", vec![])]);
    let skipped = |v: &Value| -> Vec<String> {
        v["skipped"].as_array().unwrap().iter().map(|e| format!("{} {}", e["instance"].as_str().unwrap(), e["source"].as_str().unwrap())).collect()
    };

    let plan = run(&mut s, "font.compilePlan", json!({"formats": ["variable"], "destination": dest, "sections": ["outputs"]}));
    let planned: Vec<&str> = plan["outputs"].as_array().unwrap().iter().map(|o| o["files"][0]["name"].as_str().unwrap()).collect();
    assert_eq!(planned, ["Sub/VF/Deep.ttf", "Plain.ttf"]);
    assert_eq!(skipped(&plan), ["Up variable", "Bad variable"]);

    // Outside the desktop app, a font whose Export Folder climbs out of the destination is skipped.
    let check = run(&mut s, "file.exportCheck", json!({"tab": "variable", "params": {"destination": dest}}));
    assert_eq!((skipped(&check), &check["ok"]), (vec!["Up variable".to_string(), "Bad variable".to_string()], &json!(true)), "{check}");
    for (command, params) in [
        ("file.exportVariable", json!({"destination": dest, "timestamp": 0})),
        ("font.compile", json!({"formats": ["variable"], "destination": dest, "timestamp": 0})),
    ] {
        let out = run(&mut s, command, params);
        assert_eq!(names(&dir), ["out/Plain.ttf", "out/Sub/VF/Deep.ttf"], "{command}");
        assert_eq!(skipped(&out), ["Up variable", "Bad variable"], "{command}: {out}");
        assert!(out["skipped"][0]["reason"].as_str().unwrap().contains("outside the export destination"), "{command}: {out}");
        assert!(out["skipped"][1]["reason"].as_str().unwrap().contains("absolute"), "{command}: {out}");
        std::fs::remove_dir_all(&dest).unwrap();
    }

    // Nothing left to write is an error, and the check says so.
    let only = json!({"settings": ["Up"], "destination": dest, "timestamp": 0});
    let e = s.execute("file.exportVariable", &only).unwrap_err().to_string();
    assert!(e.contains("nothing could be built") && !dest.exists(), "{e}");
    let check = run(&mut s, "file.exportCheck", json!({"tab": "variable", "params": only}));
    assert_eq!(check["ok"], json!(false), "{check}");

    // One file is written where the destination says.
    run(&mut s, "file.exportVariable", json!({"settings": ["Up"], "destination": dest.join("One.ttf"), "timestamp": 0}));
    assert_eq!(names(&dir), ["out/One.ttf"]);
    std::fs::remove_dir_all(&dest).unwrap();

    // The font's folder is for the settings without one; the app may write outside, with a warning.
    add_param(&mut s, false, "Export Folder", text("all"));
    s.set_export_outside(true);
    let plan = run(&mut s, "font.compilePlan", json!({"formats": ["variable"], "destination": dest, "sections": ["outputs"]}));
    assert_eq!(skipped(&plan), ["Bad variable"]);
    let out = run(&mut s, "file.exportVariable", json!({"destination": dest, "timestamp": 0}));
    assert_eq!(names(&dir), ["out/Sub/VF/Deep.ttf", "out/all/Plain.ttf", "x/Up.ttf"]);
    assert_eq!((skipped(&out), warned(&out, "outside the export destination")), (vec!["Bad variable".to_string()], 1), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `Disable Masters` by a master's id leaves the master out of the exported font.
#[test]
fn disable_masters_takes_a_master_id_at_export() {
    let mut s = variable_session(vec![("Full", vec![]), ("Reduced", vec![("Disable Masters", text("mid"))])]);
    s.edit("third master", |font| {
        let mut mid = font.masters[1].clone();
        (mid.id, mid.name, mid.location) = ("mid".into(), "Ultra".into(), PerAxis::as_read(vec![1000.0]));
        Arc::make_mut(&mut font.masters).push(mid);
        let mut h = font.glyph_mut("H")?;
        let mut layer = h.layers[1].clone();
        (layer.id, layer.master) = ("mid".into(), "mid".into());
        h.layers.push(layer);
        Ok(())
    })
    .unwrap();
    let (fonts, out) = export_variable(&mut s);
    let max = |name: &str| skrifa::FontRef::new(instance(&fonts, name)).unwrap().axes().get(0).unwrap().max_value();
    assert_eq!((max("Full"), max("Reduced")), (1000.0, 900.0), "{out}");
}

/// `filter.roundCorners.compatible`: in Thin the corners meet and one of Black's is straight, yet every source keeps the same
/// nodes, whatever the radius. A variable font whose setting rounds corners is built from such outlines.
#[test]
fn round_corners_keeps_the_masters_alike_where_corners_meet() {
    for curve in [NodeKind::Curve, NodeKind::QCurve] {
        let mut s = variable_session(vec![("VF", vec![("Filter", text("RoundCorner;40"))])]);
        s.edit("bars", |font| {
            for layer in &mut font.glyph_mut("H")?.layers {
                // The width of the bar, and how far the node in its left side stands out: in Thin it is no corner.
                let (wide, out) = match layer.id.as_str() {
                    "thin" => (30.0, 0.0),
                    "black" => (300.0, 60.0),
                    _ => (165.0, 30.0),
                };
                let line = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
                let off = |x: f64, y: f64| Node::new(x, y, NodeKind::OffCurve);
                let nodes = vec![
                    line(0.0, 0.0),
                    line(wide, 0.0),
                    line(wide, 300.0),
                    line(wide * 2.0, 300.0),
                    off(wide * 2.0, 330.0),
                    off(wide * 1.5, 340.0),
                    Node::new(wide, 340.0, curve),
                    line(wide, 700.0),
                    line(0.0, 700.0),
                    line(-out, 350.0),
                ];
                layer.shapes = vec![Shape::Path(Contour::new(true, nodes))];
            }
            Ok(())
        })
        .unwrap();
        let nodes = |s: &Session| -> Vec<Vec<NodeKind>> {
            let glyph = s.font().unwrap().glyph("H").unwrap();
            let kinds = |layer: &glyphcraft_engine::model::Layer| match &layer.shapes[0] {
                Shape::Path(path) => path.nodes.iter().map(|node| node.kind).collect(),
                _ => Vec::new(),
            };
            glyph.layers.iter().map(kinds).collect()
        };
        let mut made = Vec::new();
        for (radius, visual) in [(0.0, false), (3.0, true), (40.0, false), (40.0, true), (1000.0, false)] {
            let mut params = json!({"glyph": "H", "layers": ["thin", "black", "h500"], "radius": radius, "visualCorrections": visual});
            if radius == 40.0 {
                run(&mut s, "filter.roundCorners", params.clone());
                let plain = nodes(&s);
                assert_ne!(plain[0], plain[1], "the corners of Thin have to meet");
                run(&mut s, "edit.undo", json!({}));
            }
            params["compatible"] = json!(true);
            run(&mut s, "filter.roundCorners", params);
            made.extend(nodes(&s));
            run(&mut s, "edit.undo", json!({}));
        }
        assert!(made.iter().all(|kinds| *kinds == made[0]), "{made:?}");

        let (fonts, out) = export_variable(&mut s);
        assert_eq!(warned(&out, "Compatible Outlines on these glyphs"), 1, "{out}");
        let bytes = instance(&fonts, "VF");
        let (thin, black) = (probe_at(bytes, 'H', 100.0), probe_at(bytes, 'H', 900.0));
        assert_eq!(thin.points, black.points);
    }
}

/// `filter.offsetCurve.keepCompatible`: a setting's Offset Curve that closes the slot of Black's
/// `H` (15 units) but not of Thin's (100) runs again with Keep Compatible, and the font builds.
#[test]
fn offset_curve_falls_back_to_keep_compatible_in_a_variable_font() {
    let offset = vec![("Filter", text("OffsetCurve;10;10;0;0.5"))];
    let mut s = variable_session(vec![("VF", offset)]);
    s.edit("slot", |font| {
        for layer in &mut font.glyph_mut("H")?.layers {
            let (left, right) = match layer.id.as_str() {
                "thin" => (150.0, 250.0),
                "black" => (192.0, 207.0),
                _ => (170.0, 230.0),
            };
            let points = [(0.0, 0.0), (400.0, 0.0), (400.0, 700.0), (right, 700.0), (right, 100.0), (left, 100.0), (left, 700.0), (0.0, 700.0)];
            let nodes = points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect();
            layer.shapes = vec![Shape::Path(Contour::new(true, nodes))];
        }
        Ok(())
    })
    .unwrap();
    let (fonts, out) = export_variable(&mut s);
    assert_eq!(warned(&out, "Keep Compatible on these glyphs"), 1, "{out}");
    assert_eq!(warned(&out, "`H`"), 1, "{out}");
    let bytes = instance(&fonts, "VF");
    let (thin, black) = (probe_at(bytes, 'H', 100.0), probe_at(bytes, 'H', 900.0));
    assert_eq!(thin.points, black.points);
    assert_eq!((black.x_min, black.x_max), (-10.0, 410.0));
}

/// `n` with an `*origin` anchor at x 40 in every source, and `m` a composite of it whose intermediate layer draws `n` at
/// that location: the filter runs on every source of `m` with the same shift.
#[test]
fn a_filter_shifts_every_source_of_a_composite_by_its_bases_origin() {
    use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Layer, Master};
    let layer = |master: &str, id: &str, shape: Shape| {
        let mut l = Layer::new(master, 600.0);
        l.id = id.into();
        l.shapes = vec![shape];
        l
    };
    let rect = |x1: f64| Shape::Path(Contour::rect(0.0, 0.0, x1, 700.0));
    let component = || Shape::Component(Component::new("n", 0.0, 0.0));
    let mut f = Font::new("Origin Filter");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = f.masters[0].clone();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..template.clone() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..template },
    ]);
    let filter = Params(vec![Param::new("Filter", text("Transformations;OffsetX:20;"))]);
    f.instances = Arc::new(vec![Instance { name: "VF".into(), kind: Some("variable".into()), params: filter, ..Instance::default() }]);
    let mut n = Glyph::new("n");
    n.unicodes = vec![0x6E];
    n.layers = vec![layer("thin", "thin", rect(100.0)), layer("black", "black", rect(300.0)), layer("thin", "n500", rect(260.0))];
    let mut m = Glyph::new("m");
    m.unicodes = vec![0x6D];
    m.layers = vec![layer("thin", "thin", component()), layer("black", "black", component()), layer("thin", "m500", component())];
    for g in [&mut n, &mut m] {
        g.layers[2].info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    }
    for l in &mut n.layers {
        l.anchors.push(Anchor::new("*origin", 40.0, 0.0));
    }
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(n), Arc::new(m)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let out = run(&mut s, "file.exportVariable", json!({"timestamp": 0}));
    let data = out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap();
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
    for c in ['n', 'm'] {
        for (wght, right) in [(100.0, 100.0), (500.0, 260.0), (900.0, 300.0)] {
            let p = probe_at(&bytes, c, wght);
            assert!((p.x_min + 20.0).abs() < 0.5 && (p.x_max - (right - 20.0)).abs() < 0.5, "`{c}` at {wght}: {} to {}", p.x_min, p.x_max);
        }
    }
}

/// A static instance: name, weight and parameters.
type Placed<'a> = (&'a str, f64, Vec<(&'a str, PValue)>);

/// Two masters, Thin (100, the origin) and Black (700), and these static instances. In
/// Thin and Black, `H` is a rectangle from x 30 to 330 and from 90 to 690, with advances 600 and 900; `B` is a composite
/// of it placed at x 12 and 42; `S` is a smart component halfway between bars 90 and 330 wide, and 180 and 600. The pair
/// H H is kerned by -30 and -90.
fn between_masters(instances: Vec<Placed<'_>>) -> Session {
    use glyphcraft_engine::model::{
        Axis, Extra, Font, Glyph, GlyphInfo, GlyphInfoBox, GlyphTable, Layer, Master, PartProperty, SmartPole, SmartValue,
    };
    let layer = |master: &str, width: f64, shape: Shape| {
        let mut l = Layer::new(master, width);
        l.id = master.into();
        l.shapes = vec![shape];
        l
    };
    let bar = |x0: f64, x1: f64| Shape::Path(Contour::rect(x0, 0.0, x1, 700.0));
    let glyph = |name: &str, c: Option<char>, layers: Vec<Layer>| {
        let mut g = Glyph::new(name);
        g.unicodes = c.map(u32::from).into_iter().collect();
        g.layers = layers;
        g
    };
    let placed = |x: f64| {
        let mut c = Component::new("H", x, 0.0);
        c.info = ComponentInfoBox::new(ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
        Shape::Component(c)
    };
    let smart = || {
        let mut c = Component::new("_part.bar", 0.0, 0.0);
        let smart_values = vec![SmartValue { property: "Width".into(), value: 50.0 }];
        c.info = ComponentInfoBox::new(ComponentInfo { smart_values, alignment: Alignment::Disabled, ..Default::default() });
        Shape::Component(c)
    };
    let pole = |master: &str, id: &str, top: bool, x1: f64| {
        let mut l = layer(master, 600.0, bar(0.0, x1));
        l.id = id.into();
        l.info.attrs.smart_poles = vec![SmartPole { property: "Width".into(), top }];
        l
    };
    let mut part = glyph(
        "_part.bar",
        None,
        vec![
            pole("thin", "thin", false, 90.0),
            pole("thin", "thinWide", true, 330.0),
            pole("black", "black", false, 180.0),
            pole("black", "blackWide", true, 600.0),
        ],
    );
    let width = PartProperty { name: "Width".into(), bottom_value: 0.0, top_value: 100.0, bottom_name: None, top_name: None, extra: Extra::new() };
    part.info = GlyphInfoBox::new(GlyphInfo { parts: vec![width], ..Default::default() });

    let mut f = Font::new("Between");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = f.masters[0].clone();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..template.clone() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![700.0]), ..template },
    ]);
    f.glyphs = GlyphTable::from_glyphs(vec![
        Arc::new(glyph("H", Some('H'), vec![layer("thin", 600.0, bar(30.0, 330.0)), layer("black", 900.0, bar(90.0, 690.0))])),
        Arc::new(glyph("B", Some('B'), vec![layer("thin", 600.0, placed(12.0)), layer("black", 900.0, placed(42.0))])),
        Arc::new(glyph("S", Some('S'), vec![layer("thin", 600.0, smart()), layer("black", 900.0, smart())])),
        Arc::new(part),
    ]);
    let kerning = Arc::make_mut(&mut f.kerning);
    kerning.ltr.set("thin", "H", "H", -30.0);
    kerning.ltr.set("black", "H", "H", -90.0);
    let instance = |(name, at, params): (&str, f64, Vec<(&str, PValue)>)| {
        let params = Params(params.into_iter().map(|(k, v)| Param::new(k, v)).collect());
        Instance { name: name.into(), location: PerAxis::as_read(vec![at]), params, exports: true, ..Instance::default() }
    };
    f.instances = Arc::new(instances.into_iter().map(instance).collect());
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

/// The TrueType font `caller` builds for the only instance of `s`.
fn built_by(s: &mut Session, caller: &str) -> Vec<u8> {
    static BUILDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = temp(&format!("built-{}", BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let out = dir.join("out");
    let bytes = match caller {
        "file.exportStatic" => export(s, json!({"timestamp": 0})).0.remove(0).1,
        "font.compile" => {
            let r = run(s, caller, json!({"formats": ["ttf"], "instances": true, "destination": out, "timestamp": 0}));
            std::fs::read(r["fonts"][0]["files"][0]["path"].as_str().unwrap()).unwrap()
        }
        "project.export" => {
            let source = dir.join("Between.glyphcraft");
            run(s, "file.saveAs", json!({"path": source}));
            let mut p = Session::new();
            run(&mut p, "file.newProject", json!({"font": source}));
            run(&mut p, "project.setExportDestination", json!({"folder": out}));
            run(&mut p, "project.save", json!({"path": dir.join("p.glyphcraftproject")}));
            run(&mut p, caller, json!({"timestamp": 0}));
            let file = names(&out).into_iter().find(|n| n.ends_with(".ttf")).unwrap();
            std::fs::read(out.join(file)).unwrap()
        }
        other => panic!("{other}"),
    };
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

fn has_font_program(bytes: &[u8]) -> bool {
    skrifa::FontRef::new(bytes).unwrap().table_data(skrifa::Tag::new(b"fpgm")).is_some()
}

/// What a font of [`between_masters`] shows: units per em, H's left, right and advance, B's left and whether it is a
/// composite, S's left and right, and whether it is hinted.
#[derive(Debug, PartialEq)]
struct Shown {
    upm: u16,
    h: [f32; 3],
    b: (f32, bool),
    s: [f32; 2],
    hinted: bool,
}

fn shown(bytes: &[u8]) -> Shown {
    let (h, b, s) = (probe(bytes, 'H'), probe(bytes, 'B'), probe(bytes, 'S'));
    Shown {
        upm: units_per_em(bytes),
        h: [h.x_min, h.x_max, advance_at(bytes, 0.0)],
        b: (b.x_min, is_composite(bytes, 'B')),
        s: [s.x_min, s.x_max],
        hinted: has_font_program(bytes),
    }
}

/// `Filter`, `PreFilter`, `Scale to UPM`, `filter.customParameter.autohinting`: on the font, the origin master or the
/// instance, each runs on an instance between the masters and on one beyond them, once, in every export, and
/// `font.customParameters.effective` says that it applies.
#[test]
fn the_steps_run_on_an_instance_away_from_the_masters() {
    let moved = || text("Transformations;OffsetX:30");
    let plain = |at: f64| {
        if at == 300.0 {
            Shown { upm: 1000, h: [50.0, 450.0, 700.0], b: (72.0, true), s: [0.0, 270.0], hinted: false }
        } else {
            Shown { upm: 1000, h: [120.0, 870.0, 1050.0], b: (177.0, true), s: [0.0, 480.0], hinted: false }
        }
    };
    let shifted =
        |p: Shown, composite: bool| Shown { h: [p.h[0] + 30.0, p.h[1] + 30.0, p.h[2]], b: (p.b.0 + 30.0, composite), s: p.s.map(|x| x + 30.0), ..p };
    let doubled = |p: Shown| Shown { upm: 2000, h: p.h.map(|x| x * 2.0), b: (p.b.0 * 2.0, true), s: p.s.map(|x| x * 2.0), ..p };
    for at in [300.0, 1000.0] {
        assert_eq!(shown(&built_by(&mut between_masters(vec![("Away", at, vec![])]), "file.exportStatic")), plain(at), "at {at}, no step");
        for (name, value, wanted) in [
            ("Filter", moved(), shifted(plain(at), false)),
            ("PreFilter", moved(), shifted(plain(at), true)),
            ("Scale to UPM", text("2000"), doubled(plain(at))),
            ("Filter", text("Autohinting"), Shown { hinted: true, ..plain(at) }),
        ] {
            for level in ["font", "master", "instance"] {
                let own = if level == "instance" { vec![(name, value.clone())] } else { vec![] };
                let mut s = between_masters(vec![("Away", at, own)]);
                if level != "instance" {
                    add_param(&mut s, level == "master", name, value.clone());
                }
                let place = format!("{name} {value:?} on the {level}, at {at}");
                for caller in ["file.exportStatic", "font.compile", "project.export"] {
                    assert_eq!(shown(&built_by(&mut s, caller)), wanted, "{place}, {caller}");
                }
                let effective = run(&mut s, "font.customParameters.effective", json!({"scope": "instance", "target": "Away"}));
                let entries: Vec<&Value> = effective["parameters"].as_array().unwrap().iter().filter(|p| p["name"] == name).collect();
                assert!(entries.len() == 1 && entries[0]["effect"] == "applies", "{place}: {effective}");
            }
        }
    }
}

/// An instance that is drawn from an alternate layer, or that Local Interpolation takes away from its master, gets its
/// filters on the drawing it exports, not on the master's.
#[test]
fn a_filter_runs_on_the_drawing_an_instance_at_a_master_takes() {
    use glyphcraft_engine::model::AxisRule;
    let filter = |name: &'static str| (name, text("Transformations;OffsetX:30"));
    for (name, composite) in [("Filter", false), ("PreFilter", true)] {
        let mut s = between_masters(vec![("Black", 700.0, vec![filter(name)])]);
        s.edit("alternate", |font| {
            let mut h = font.glyph_mut("H")?;
            for (i, (id, x0, x1)) in [("thinAlternate", 0.0, 300.0), ("blackAlternate", 10.0, 700.0)].into_iter().enumerate() {
                let mut l = h.layers[i].clone();
                l.id = id.into();
                l.shapes = vec![Shape::Path(Contour::rect(x0, 0.0, x1, 700.0))];
                l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
                h.layers.push(l);
            }
            Ok(())
        })
        .unwrap();
        let bytes = built_by(&mut s, "file.exportStatic");
        assert_eq!((probe(&bytes, 'H').x_min, probe(&bytes, 'H').x_max), (40.0, 730.0), "{name}");
        assert_eq!((probe(&bytes, 'B').x_min, is_composite(&bytes, 'B')), (82.0, composite), "{name}");

        let local = ("Local Interpolation", text("700; include: H"));
        let bytes = built_by(&mut between_masters(vec![("Thin", 100.0, vec![local, filter(name)])]), "file.exportStatic");
        assert_eq!((probe(&bytes, 'H').x_min, probe(&bytes, 'H').x_max), (120.0, 720.0), "{name}, Local Interpolation");
    }
}

/// An instance at a master runs the steps of that master, not of the origin master, also when an alternate layer or Local
/// Interpolation has it interpolated.
#[test]
fn an_interpolated_instance_at_a_master_runs_the_steps_of_that_master() {
    use glyphcraft_engine::model::AxisRule;
    for interpolated in ["not", "by an alternate layer", "by Local Interpolation"] {
        let own = if interpolated == "by Local Interpolation" { vec![("Local Interpolation", text("100; include: S"))] } else { vec![] };
        let mut s = between_masters(vec![("Black", 700.0, own)]);
        s.edit("steps", |font| {
            for (master, offset, upm) in [(0, 5, "500"), (1, 30, "2000")] {
                let params = &mut Arc::make_mut(&mut font.masters)[master].params.0;
                params.push(Param::new("Filter", text(&format!("Transformations;OffsetX:{offset}"))));
                params.push(Param::new("Scale to UPM", text(upm)));
            }
            if interpolated == "by an alternate layer" {
                let mut b = font.glyph_mut("B")?;
                for (i, id) in ["thinAlternate", "blackAlternate"].into_iter().enumerate() {
                    let mut l = b.layers[i].clone();
                    l.id = id.into();
                    l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
                    b.layers.push(l);
                }
            }
            Ok(())
        })
        .unwrap();
        let bytes = built_by(&mut s, "file.exportStatic");
        let h = probe(&bytes, 'H');
        assert_eq!((units_per_em(&bytes), h.x_min, h.x_max), (2000, 210.0, 1410.0), "interpolated: {interpolated}");
    }
}

/// In a designspace, whose masters' font-information numbers count as 0 where a master has none, a Scale to UPM that only
/// a master other than the origin has scales no instance away from it, and does not mix with the font's.
#[test]
fn a_scale_of_another_master_of_a_designspace_does_not_scale_an_instance_between() {
    use glyphcraft_engine::model::plist::Number;
    let size = |upm: i64| Param::new("Scale to UPM", PValue::Number(Number::int(upm)));
    for (shared, wanted) in [(None, 1000), (Some(2000), 2000)] {
        let mut s = between_masters(vec![("Away", 300.0, vec![])]);
        s.edit("sizes", |font| {
            font.source.format = glyphcraft_engine::model::SourceFormat::Designspace;
            Arc::make_mut(&mut font.masters)[1].params.0.push(size(4000));
            Arc::make_mut(&mut font.info).params.0.extend(shared.map(size));
            Ok(())
        })
        .unwrap();
        assert_eq!(units_per_em(&built_by(&mut s, "file.exportStatic")), wanted, "the font's size: {shared:?}");
    }
}

/// An instance away from the masters is, without a step, the font the compiler interpolates, byte for byte. Running a
/// step that changes no glyph gives the same font, and Scale to UPM gives the font a source scaled by hand gives, its
/// kerning included.
#[test]
fn an_instance_away_from_the_masters_without_a_step_is_the_compilers_font() {
    use glyphcraft_engine::compile::{DataRef, Flavour, Options, compile};
    use glyphcraft_engine::model::Target;
    let one = |params: Vec<(&'static str, PValue)>| between_masters(vec![("Away", 300.0, params)]);
    let exported = |s: &mut Session| export(s, json!({"timestamp": 0, "versionStamp": false})).0.remove(0).1;

    let mut s = one(vec![]);
    let plain = exported(&mut s);
    let options = Options { glyph_data: DataRef(Some(s.glyph_data().unwrap())), ..Options::default() };
    let compiled = compile(s.font().unwrap(), &Target::Instance(0), Flavour::TrueType, &options).unwrap();
    assert!(plain == compiled.bytes, "no step, no change");
    let idle = exported(&mut one(vec![("PreFilter", text("Transformations;OffsetX:30;include:none"))]));
    assert!(plain == idle, "a step on no glyph");

    let scaled = exported(&mut one(vec![("Scale to UPM", text("2000"))]));
    let mut by_hand = one(vec![]);
    run(&mut by_hand, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 2000}));
    assert!(skrifa::FontRef::new(&scaled).unwrap().gpos().is_ok(), "the pair is kerned");
    assert!(scaled == exported(&mut by_hand), "the same font as from the scaled source");
}

/// A Scale to UPM that is no size is reported once for an instance between the masters, by the plan too.
#[test]
fn a_bad_scale_between_the_masters_is_reported() {
    let mut s = between_masters(vec![("Away", 300.0, vec![("Scale to UPM", text("7"))])]);
    for (command, params) in [
        ("file.exportStatic", json!({"timestamp": 0})),
        ("font.compile", json!({"formats": ["ttf"], "instances": true, "timestamp": 0})),
        ("font.compilePlan", json!({"formats": ["ttf"], "instances": true})),
    ] {
        let out = run(&mut s, command, params);
        assert_eq!(warned(&out, "Scale to UPM parameter was not used"), 1, "{command}: {out}");
    }
}

/// The audit's binary checks, a document's proof and Text Preview read the font the export writes: Filter and Scale to
/// UPM run, at a master and between the masters.
#[test]
fn what_checks_or_shows_an_export_reads_the_font_it_writes() {
    use glyphcraft_engine::cmd::audit_services::EngineServices;
    use glyphcraft_engine::compile::{Flavour, Options};
    use glyphcraft_engine::preview_font::drawn_font;
    use glyphcraft_engine::preview_shapers::PreviewPlace;
    let steps = || vec![("Filter", text("Transformations;OffsetX:30")), ("Scale to UPM", text("2000"))];
    for at in [400.0, 700.0] {
        let mut s = between_masters(vec![("One", at, steps())]);
        let exported = shown(&built_by(&mut s, "file.exportStatic"));
        assert_eq!((exported.upm, exported.b.1), (2000, false), "at {at}");

        let (audited, notes) = EngineServices::default().compile_all(s.font().unwrap(), &Options::default(), &[Flavour::TrueType, Flavour::Cff]);
        let of = |format: &str| &audited.iter().find(|c| c.format == format && !c.variable).unwrap_or_else(|| panic!("{format}: {notes:?}")).bytes;
        assert_eq!(shown(of("ttf")), exported, "the audit at {at}");
        assert_eq!(units_per_em(of("otf")), 2000, "the audit's CFF font at {at}");

        let drawn = drawn_font(&mut s, &PreviewPlace::Instance(0)).unwrap().unwrap();
        assert_eq!(shown(&drawn.bytes), exported, "Text Preview at {at}");

        let head = run(&mut s, "tables.tree", json!({"document": true, "instance": "One", "table": "head", "search": "unitsPerEm"}));
        assert!(head.to_string().contains("2000"), "the proof's font at {at}: {head}");
    }

    let s = variable_session(vec![("VF", vec![("Scale to UPM", text("2000"))])]);
    let (audited, notes) = EngineServices::default().compile_all(s.font().unwrap(), &Options::default(), &[Flavour::TrueType]);
    let variable = audited.iter().find(|c| c.variable).unwrap_or_else(|| panic!("{notes:?}"));
    assert_eq!(units_per_em(&variable.bytes), 2000, "the audit's variable font");
}

/// Text Preview lays text out in the document's units, and a font of other units per em is drawn at the same size.
#[test]
fn a_text_preview_of_a_scaled_instance_keeps_its_size() {
    let picture = |params: Vec<(&str, PValue)>| {
        let mut s = between_masters(vec![("Black", 700.0, params)]);
        let out = run(&mut s, "textPreview.render", json!({"text": "HBS", "instance": "Black", "format": "svg"}));
        assert_eq!(out["compiled"], true, "{out}");
        (out["svg"].clone(), out["width"].clone())
    };
    let plain = picture(vec![]);
    assert_eq!(picture(vec![("Scale to UPM", text("2000"))]), plain);
    assert_ne!(picture(vec![("Filter", text("Transformations;OffsetX:30"))]).0, plain.0, "a filter shows");
}

/// A document's proof made on another thread runs the session's filter modules.
#[test]
fn a_proof_on_another_thread_runs_the_filter_modules_of_the_session() {
    use glyphcraft_engine::cmd::proof::document_proof;
    let params = json!({"document": true, "layout": "outline", "glyphs": ["A"]});
    let data = |r: &Value| r["proofs"][0]["dataBase64"].as_str().unwrap().to_string();
    let plain = data(&run(&mut font_with_square(), "font.proof", params.clone()));

    let mut s = font_with_square();
    add_param(&mut s, false, "Filter", text("Square"));
    let proof = document_proof(&mut s, params.clone()).unwrap();
    let (made, _) = std::thread::spawn(move || proof.run()).join().unwrap();
    let made = data(&made.unwrap());
    assert!(made != plain, "the module ran");
    assert!(made == data(&run(&mut s, "font.proof", params.clone())), "as in the session");

    // A module turned off since is seen without an edit.
    s.extensions_mut().registry.set_enabled("Square", false).unwrap();
    let e = s.execute("font.proof", &params).unwrap_err().to_string();
    assert!(e.contains("turned off"), "{e}");
}

/// A master whose layer carries a range exports the drawing of its `[]` layer, which is the normal one.
#[test]
fn a_master_with_a_range_exports_its_normal_drawing() {
    use glyphcraft_engine::model::{AxisRule, PerAxis};
    let mut s = between_masters(vec![]);
    s.edit("a [] layer", |font| {
        let mut h = font.glyph_mut("H")?;
        let mut normal = h.layers[0].clone();
        normal.id = "thinNormal".into();
        normal.shapes = vec![Shape::Path(Contour::rect(0.0, 0.0, 300.0, 700.0))];
        normal.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: None, max: None }]);
        h.layers[0].info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
        h.layers.push(normal);
        Ok(())
    })
    .unwrap();
    let h = probe(&built_by(&mut s, "file.exportStatic"), 'H');
    assert_eq!((h.x_min, h.x_max), (0.0, 300.0));
}

/// A Filter draws a glyph made only of a smart component, which keeps the anchors the component
/// gives it: the marks attach as without the filter, at a master, between the masters and in every
/// master of a variable font.
#[test]
fn a_filter_keeps_the_anchors_a_smart_component_gives() {
    use glyphcraft_engine::model::{Glyph, Layer};
    // The `GPOS` table of the one export, with the anchors of the smart glyph placed by `top`.
    let gpos = |at: Option<f64>, filter: bool, top: fn(f64) -> f64| -> Vec<u8> {
        let params = if filter { vec![("Filter", text("Transformations;OffsetX:30;include:none"))] } else { vec![] };
        let mut s = between_masters(vec![("One", at.unwrap_or(100.0), params)]);
        s.edit("anchors", |font| {
            for l in &mut font.glyph_mut("_part.bar")?.layers {
                let right = l.shapes.iter().find_map(|s| if let Shape::Path(p) = s { p.nodes.iter().map(|n| n.x).reduce(f64::max) } else { None });
                l.anchors.push(Anchor::new("top", top(right.unwrap()), 700.0));
            }
            let mut mark = Glyph::new("acutecomb");
            mark.unicodes = vec![0x301];
            for (id, x1) in [("thin", 60.0), ("black", 120.0)] {
                let mut l = Layer::new(id, 0.0);
                l.id = id.into();
                l.shapes = vec![Shape::Path(Contour::rect(0.0, 750.0, x1, 850.0))];
                l.anchors.push(Anchor::new("_top", x1 / 2.0, 700.0));
                mark.layers.push(l);
            }
            font.glyphs.push(mark);
            if at.is_none() {
                Arc::make_mut(&mut font.instances)[0].kind = Some("variable".into());
            }
            Ok(())
        })
        .unwrap();
        let bytes = if at.is_some() { built_by(&mut s, "file.exportStatic") } else { export_variable(&mut s).0.remove(0).1 };
        let font = skrifa::FontRef::new(&bytes).unwrap();
        let table = |tag| font.table_data(skrifa::Tag::new(tag)).map(|d| d.as_bytes().to_vec()).unwrap_or_default();
        // A variable font holds what the second master adds in `GDEF`.
        [table(b"GPOS"), table(b"GDEF")].concat()
    };
    for at in [Some(100.0), Some(700.0), Some(400.0), None] {
        let plain = gpos(at, false, |right| right / 2.0);
        assert!(plain != gpos(at, false, |right| right / 3.0), "{at:?}: the anchors of the smart glyph reach the font");
        assert!(plain == gpos(at, true, |right| right / 2.0), "{at:?}: the filter keeps them");
    }
}
