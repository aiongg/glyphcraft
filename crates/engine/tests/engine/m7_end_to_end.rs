//! Font Info, masters, exports and export steps end to end (M7 plan § 5): an agent that only runs
//! commands, as `engine.execute` does over the control channel, opens a synthetic font, sets the
//! family name, adds a German family name, adds a master and instances, links Bold Italic to
//! Regular, adds Remove Glyphs `*.alt`, Rename Glyphs `g.single=g`, a Name Table Entry, a
//! Transformations filter and Scale to UPM 2048, and exports. The font and the exported name
//! table, cmap, glyph order, head and hmtx equal the fixture `m7_end_to_end.fixture.txt`; after
//! a deliberate change, rewrite it with `GLYPHCRAFT_BLESS=1 cargo test -p glyphcraft-engine
//! --test engine m7_end_to_end::` and review the diff.
//!
//! The same file holds the plan's "Undo and failure" measure (every font-changing step is one
//! undo step; refusals leave the very same font) and its "Never crash" inputs: a 5 MB value,
//! 100,000 parameters on one master, a localized field with 10,000 languages, a Name Table Entry
//! with ID 70,000, Scale to UPM 1 and 10^9, an Import Font cycle, an Export Folder of 1,000 `..`
//! segments, and Remove Glyphs lists and patterns of hostile size. Each must answer with a result
//! or a message, quickly.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glyphcraft_engine::model::plist::{Array, Number, Value as PValue};
use glyphcraft_engine::model::{Instance, Localized, Param, Params, Property, PropertyValue};
use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn font_arc(s: &Session) -> Arc<glyphcraft_engine::model::Font> {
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
    let steps = s.doc().unwrap().history.undo.len();
    let message = match s.execute(id, &p) {
        Ok(out) => panic!("{id} {p}: expected a refusal, got {out}"),
        Err(EngineError::Internal(m)) => panic!("{id} {p}: failed unexpectedly instead of refusing: {m}"),
        Err(e) => e.to_string(),
    };
    assert!(Arc::ptr_eq(&before, &font_arc(s)), "{id} {p}: a refused command changed the font ({message})");
    assert_eq!(s.doc().unwrap().history.undo.len(), steps, "{id} {p}: a refused command added an undo step");
    message
}

fn add_param(s: &mut Session, scope: &str, name: &str, value: Value) -> Value {
    let mut p = json!({"scope": scope, "name": name, "value": value});
    if scope == "instance" {
        p["targets"] = json!(["Regular", "Bold Italic"]);
    }
    step(s, "font.customParameters.add", p)
}

fn rect(s: &mut Session, glyph: &str, layer: &str, x: f64, width: f64, advance: f64) {
    step(s, "path.addRectangle", json!({"glyph": glyph, "layer": layer, "x": x, "y": 0, "width": width, "height": 600}));
    step(s, "spacing.setWidth", json!({"glyphs": [glyph], "layer": layer, "value": advance}));
}

/// The agent's font, built with commands only.
fn seven_sans() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Untitled"}));
    let others: Vec<String> = ('A'..='Z').chain('a'..='z').map(String::from).filter(|n| n != "a" && n != "b").collect();
    step(&mut s, "glyph.removeGlyph", json!({"glyphs": others}));
    step(&mut s, "glyph.addGlyphs", json!({"text": "a.alt g.single"}));

    // The family name, and the same name in German.
    let r = step(&mut s, "font.info.set", json!({"values": {"familyName": "Seven Sans"}}));
    assert_eq!(r["changed"], json!(["familyName"]), "{r}");
    step(&mut s, "font.info.addField", json!({"scope": "font", "key": "familyNames"}));
    step(&mut s, "font.info.setLocalizedValue", json!({"key": "familyNames", "language": "DEU", "value": "Sieben Sans"}));

    // Two masters on Weight, the second a new master.
    step(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght"}));
    let regular = s.font().unwrap().masters[0].id.clone();
    step(&mut s, "font.master.set", json!({"masters": [regular], "name": "Regular", "axes": {"wght": 400}}));
    let bold = step(&mut s, "font.master.add", json!({"name": "Bold", "axes": {"wght": 700}}));
    let bold = bold["master"]["id"].as_str().unwrap().to_string();
    for (glyph, advance) in [("a", 500.0), ("b", 520.0), ("a.alt", 500.0), ("g.single", 480.0)] {
        rect(&mut s, glyph, &regular, 40.0, 300.0, advance);
        rect(&mut s, glyph, &bold, 40.0, 400.0, advance + 60.0);
    }

    // Instances at the masters; Bold Italic is linked to Regular.
    step(&mut s, "font.instance.add", json!({"styleName": "Regular", "axes": {"wght": 400}, "weightClass": 400}));
    step(&mut s, "font.instance.add", json!({"styleName": "Bold Italic", "axes": {"wght": 700}, "weightClass": 700}));
    let r = step(
        &mut s,
        "font.instance.setStyleLinking",
        json!({"instances": ["Bold Italic"], "isBold": true, "isItalic": true, "linkStyle": "Regular"}),
    );
    assert!(r.is_object(), "{r}");

    // The export steps, as font parameters.
    add_param(&mut s, "font", "Remove Glyphs", json!(["*.alt"]));
    add_param(&mut s, "font", "Rename Glyphs", json!(["g.single=g"]));
    add_param(&mut s, "font", "Name Table Entry", json!("25; Prefix"));
    add_param(&mut s, "instance", "Filter", json!("Transformations;OffsetX:10;include:a"));
    add_param(&mut s, "font", "Scale to UPM", json!(2048));
    s
}

#[test]
fn an_agent_builds_and_exports_a_font() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-m7-end-to-end-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = seven_sans();
    let mut fixture = String::new();
    writeln!(fixture, "# font").unwrap();
    describe_font(&mut fixture, &mut s);

    // The Font Info of each scope reads back what the commands set.
    let info = run(&mut s, "font.info.get", json!({}));
    assert_eq!(info["familyName"], "Seven Sans", "{info}");
    let names = run(&mut s, "font.info.get", json!({"keys": ["familyNames"]}));
    assert_eq!(names["familyNames"], json!([{"language": "dflt", "value": "Seven Sans"}, {"language": "DEU", "value": "Sieben Sans"}]));
    let linked = run(&mut s, "font.info.get", json!({"scope": "instance", "target": "Bold Italic"}));
    assert_eq!(linked["weightClass"].as_f64(), Some(700.0), "{linked}");

    // The glyph set after export: Remove Glyphs and Rename Glyphs applied.
    let export = run(&mut s, "file.exportStatic", json!({"destination": dir.join("static"), "timestamp": 0}));
    writeln!(fixture, "# static export\nskipped {}", export["skipped"]).unwrap();
    let fonts = export["fonts"].as_array().unwrap();
    let names: Vec<&str> = fonts.iter().map(|f| f["instance"].as_str().unwrap()).collect();
    assert_eq!(names, ["Regular", "Bold Italic"], "{export}");
    let mut upm = Vec::new();
    for f in fonts {
        let path = PathBuf::from(f["files"][0]["path"].as_str().unwrap());
        let bytes = std::fs::read(&path).unwrap();
        writeln!(fixture, "## {} ({})", f["instance"].as_str().unwrap(), path.file_name().unwrap().to_string_lossy()).unwrap();
        let facts = describe_binary(&mut fixture, &bytes);
        assert!(facts.order.iter().all(|g| g != "a.alt" && g != "g.single"), "{:?}", facts.order);
        assert!(facts.order.iter().any(|g| g == "g"), "g.single is renamed to g: {:?}", facts.order);
        assert!(facts.names.iter().any(|(id, text)| *id == 25 && text == "Prefix"), "Name Table Entry: {:?}", facts.names);
        upm.push(facts.units_per_em);
    }
    assert_eq!(upm, [2048, 2048], "Scale to UPM");

    check_fixture(&fixture);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Compares `text` with the fixture, or writes it when `GLYPHCRAFT_BLESS` is set.
fn check_fixture(text: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/engine/m7_end_to_end.fixture.txt");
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

/// The font as the commands left it: Font Info of each scope, parameters, and the glyphs' widths.
fn describe_font(out: &mut String, s: &mut Session) {
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    let font_info = run(s, "font.info.get", json!({}));
    writeln!(out, "font {}", serde_json::to_string(&font_info).unwrap()).unwrap();
    for id in &ids {
        let m = run(s, "font.info.get", json!({"scope": "master", "target": id}));
        writeln!(out, "master {}", serde_json::to_string(&m).unwrap()).unwrap();
    }
    let count = s.font().unwrap().instances.len();
    for i in 0..count {
        let x = run(s, "font.info.get", json!({"scope": "instance", "target": i}));
        writeln!(out, "instance {}", serde_json::to_string(&x).unwrap()).unwrap();
    }
    let font = s.font().unwrap();
    for g in font.glyphs.iter() {
        let widths: Vec<String> = g.layers.iter().map(|l| format!("{}", l.width)).collect();
        writeln!(out, "glyph {} {:?} widths {}", g.name, g.unicodes, widths.join(" ")).unwrap();
    }
}

/// What the checks read from an exported font.
struct Binary {
    order: Vec<String>,
    names: Vec<(u16, String)>,
    units_per_em: u16,
}

/// The font's glyph order, cmap, head, hmtx and Windows name records, into the fixture.
fn describe_binary(out: &mut String, bytes: &[u8]) -> Binary {
    let font = FontRef::new(bytes).unwrap();
    let count = u32::from(font.maxp().unwrap().num_glyphs());
    let hmtx = font.hmtx().unwrap();
    let order: Vec<String> = (0..count)
        .map(GlyphId::new)
        .map(|g| font.glyph_names().get(g).map_or_else(|| format!("gid{}", g.to_u32()), |n| n.as_str().to_string()))
        .collect();
    let advances: Vec<String> = (0..count).map(GlyphId::new).map(|g| hmtx.advance(g).unwrap_or(0).to_string()).collect();
    writeln!(out, "glyph order {order:?}").unwrap();
    writeln!(out, "hmtx {}", advances.join(" ")).unwrap();
    let cmap: Vec<String> = font.charmap().mappings().map(|(c, g)| format!("U+{c:04X}→{}", g.to_u32())).collect();
    writeln!(out, "cmap {}", cmap.join(" ")).unwrap();
    let head = font.head().unwrap();
    writeln!(out, "head unitsPerEm {} macStyle {:?} fontRevision {}", head.units_per_em(), head.mac_style(), head.font_revision().to_f32()).unwrap();
    let name = font.name().unwrap();
    let mut names = Vec::new();
    for record in name.name_record() {
        if record.platform_id() != 3 {
            continue;
        }
        let text = record.string(name.string_data()).map(|s| s.to_string()).unwrap_or_default();
        // The version string carries the program's version.
        if record.name_id().to_u16() != 5 {
            writeln!(out, "name {} lang {:#06x} {text:?}", record.name_id().to_u16(), record.language_id()).unwrap();
        }
        if record.language_id() == 0x409 {
            names.push((record.name_id().to_u16(), text));
        }
    }
    Binary { order, names, units_per_em: head.units_per_em() }
}

#[test]
fn refusals_leave_the_font_unchanged() {
    let mut s = seven_sans();
    refused(&mut s, "font.info.set", json!({"values": {"unitsPerEm": 20_000}}));
    refused(&mut s, "font.info.set", json!({"values": {"familyName": 5}}));
    refused(&mut s, "font.info.set", json!({"scope": "master", "values": {"name": "No target"}}));
    refused(&mut s, "font.info.set", json!({"scope": "instance", "targets": ["Nobody"], "values": {"weightClass": 500}}));
    refused(&mut s, "font.info.setLocalizedValue", json!({"key": "familyNames", "language": "XYZ", "value": "?"}));
    // A parameter of the wrong kind, of the wrong scope, and a duplicate-free Name Table Entry for ID 1.
    refused(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "typoAscender", "value": "tall"}));
    refused(&mut s, "font.customParameters.add", json!({"scope": "master", "name": "glyphOrder", "value": ["A"]}));
    refused(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Name Table Entry", "value": "1; Family"}));
    refused(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Scale to UPM", "value": 8}));
    // The last master stays; a master that is not there is no target.
    let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    refused(&mut s, "font.master.remove", json!({"masters": masters}));
    refused(&mut s, "font.master.remove", json!({"masters": ["nobody"]}));
    // Scaling past the coordinate limit.
    refused(&mut s, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 20_000}));
    refused(&mut s, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 0}));
}

// ---------- hostile input ----------

/// How long one command may take on a hostile font in a debug build.
const PATIENCE: Duration = Duration::from_secs(30);

/// Runs the M7 commands on a hostile font: each answers with a result or a message within
/// [`PATIENCE`], and a refusal leaves the font as it was. A command that changed the font is
/// undone, so the next one sees the same input.
fn probe(what: &str, s: &mut Session) {
    let master = s.font().unwrap().masters[0].id.clone();
    let probes = [
        ("font.info.get", json!({})),
        ("font.info.get", json!({"scope": "master", "target": master})),
        ("font.info.get", json!({"scope": "instance", "target": 0})),
        ("font.info.listFields", json!({"scope": "font"})),
        ("font.customParameters.list", json!({"scope": "font"})),
        ("font.customParameters.list", json!({"scope": "master", "target": master})),
        ("font.master.list", json!({})),
        ("font.master.get", json!({"master": master})),
        ("font.instance.list", json!({})),
        ("font.instance.names", json!({})),
        ("font.compilePlan", json!({})),
        ("font.info.copyRows", json!({"scope": "font"})),
        ("font.master.duplicate", json!({"masters": [master]})),
        ("font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 2048})),
        ("font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 1})),
        ("font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 16_384})),
        ("file.exportStatic", json!({"timestamp": 0})),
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

/// A one-glyph font with one master and one instance, edited past the commands' checks as a file
/// could hold it.
fn hostile(edit: impl FnOnce(&mut glyphcraft_engine::model::Font)) -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": [{"x": 0, "y": 0}, {"x": 500, "y": 0}, {"x": 500, "y": 700}, {"x": 0, "y": 700}]}));
    s.edit("hostile", |font| {
        Arc::make_mut(&mut font.instances).push(Instance { name: "Regular".into(), ..Default::default() });
        edit(font);
        Ok(())
    })
    .unwrap();
    s
}

fn text(v: &str) -> PValue {
    PValue::String(v.into())
}

fn push_param(font: &mut glyphcraft_engine::model::Font, name: &str, value: PValue) {
    Arc::make_mut(&mut font.info).params.0.push(Param::new(name, value));
}

#[test]
fn a_five_megabyte_value() {
    let big = "x".repeat(5 << 20);
    let mut s = Session::with_document();
    // The commands refuse it with a message.
    for (id, p) in [
        ("font.customParameters.add", json!({"scope": "font", "name": "Mystery", "value": big})),
        ("font.info.set", json!({"values": {"familyName": big}})),
        ("font.note.set", json!({"text": big})),
        ("font.info.setLocalizedValue", json!({"key": "familyNames", "language": "DEU", "value": big})),
    ] {
        let e = refused(&mut s, id, p);
        assert!(!e.is_empty());
    }
    // A file that holds it is still read and answered.
    probe("5 MB value", &mut hostile(|f| push_param(f, "Mystery", text(&big))));
}

#[test]
fn a_hundred_thousand_parameters_on_one_master() {
    let mut s = hostile(|f| {
        let master = &mut Arc::make_mut(&mut f.masters)[0];
        master.params = Params((0..100_000).map(|i| Param::new(format!("Custom {i}"), text("v"))).collect());
    });
    probe("100,000 parameters", &mut s);
    let master = s.font().unwrap().masters[0].id.clone();
    refused(&mut s, "font.customParameters.add", json!({"scope": "master", "targets": [master], "name": "One more", "value": "v"}));
}

#[test]
fn ten_thousand_languages() {
    let mut s = hostile(|f| {
        let entries =
            (0..10_000).map(|i| Localized { language: format!("L{i:04}"), value: format!("Name {i}"), extra: Default::default() }).collect();
        Arc::make_mut(&mut f.info).properties.0.push(Property {
            key: "familyNames".into(),
            value: PropertyValue::Localized(entries),
            extra: Default::default(),
        });
    });
    probe("10,000 languages", &mut s);
    refused(&mut s, "font.info.setLocalizedValue", json!({"key": "familyNames", "language": "DEU", "value": "Felder"}));
}

#[test]
fn name_id_seventy_thousand() {
    let mut s = Session::with_document();
    let message = refused(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Name Table Entry", "value": "70000; Too high"}));
    assert!(message.contains("70000") || message.contains("65535") || message.contains("ID"), "{message}");
    // Stored by a file, the entry is left out of the export with no failure.
    probe("name ID 70,000", &mut hostile(|f| push_param(f, "Name Table Entry", text("70000; Too high"))));
}

#[test]
fn scale_to_upm_one_and_a_billion() {
    for value in [1, 1_000_000_000, 0, -5].map(|n| PValue::Number(Number::int(n))) {
        probe(&format!("Scale to UPM {value:?}"), &mut hostile(|f| push_param(f, "Scale to UPM", value.clone())));
    }
    for upm in [1, 1_000_000_000] {
        let mut s = hostile(|_| {});
        refused(&mut s, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": upm}));
    }
}

#[test]
fn an_import_font_cycle() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-m7-cycle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("A.glyphs"), dir.join("B.glyphs"));
    // A imports B and B imports A.
    for (here, there) in [(&a, &b), (&b, &a)] {
        let mut s = hostile(|f| push_param(f, "Import Font", text(&there.to_string_lossy())));
        run(&mut s, "file.saveAs", json!({"path": here}));
    }
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": a}));
    probe("Import Font cycle", &mut s);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_export_folder_of_a_thousand_parent_segments() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-m7-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let folder = vec![".."; 1_000].join("/");
    let mut s = hostile(|f| {
        Arc::make_mut(&mut f.instances)[0].params.0.push(Param::new("Export Folder", text(&folder)));
    });
    let before = font_arc(&s);
    let start = Instant::now();
    let result = s.execute("file.exportStatic", &json!({"destination": dir.join("out"), "timestamp": 0}));
    assert!(start.elapsed() < PATIENCE);
    if let Err(EngineError::Internal(m)) = &result {
        panic!("Export Folder of 1,000 `..` failed unexpectedly: {m}");
    }
    assert!(Arc::ptr_eq(&before, &font_arc(&s)));
    // Nothing is written outside the destination.
    let outside = dir.parent().unwrap().join("glyphcraft-m7-folder-escape");
    assert!(!outside.exists());
    if let Ok(out) = &result {
        assert_eq!(out["fonts"].as_array().map_or(0, Vec::len), 0, "the font would land outside the destination: {out}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_glyphs_lists_and_patterns_of_hostile_size() {
    let long: Vec<String> = (0..100_000).map(|i| format!("g{i}")).collect();
    let list = PValue::Array(Array { items: long.iter().map(|n| text(n)).collect(), ..Default::default() });
    probe("100,000 Remove Glyphs lines", &mut hostile(|f| push_param(f, "Remove Glyphs", list.clone())));
    let stars = PValue::Array(Array { items: vec![text(&"*".repeat(10_000))], ..Default::default() });
    probe("a pattern of 10,000 stars", &mut hostile(|f| push_param(f, "Remove Glyphs", stars.clone())));
    let mixed = PValue::Array(Array { items: vec![text(&format!("{}x", "*a".repeat(5_000)))], ..Default::default() });
    probe("a pattern of 5,000 star-a pairs", &mut hostile(|f| push_param(f, "Remove Glyphs", mixed.clone())));
}
