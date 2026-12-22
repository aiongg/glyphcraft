//! TrueType autohinting of a compiled font file (P12.layout.4): `autohint.tt.runFont`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Component, Node, NodeKind, Path as ModelPath, Shape};
use glyphcraft_tables::patch::{PatchOptions, PatchValue, TtOutline, patch_table, tt_outlines};
use glyphcraft_tables::{SfntFont, WriteOptions};
use serde_json::{Value, json};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, SmoothMode, Target};
use skrifa::{FontRef, MetadataProvider as _};

/// `x` 500 high, `H` 700 high, the round `o` from -12 to 512, whose highest and lowest points the
/// export leaves implied, and `eacute`, a composite of `x` moved right by 30.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let off = |x, y| Node::new(x, y, NodeKind::OffCurve);
        let on = |x, y| Node::new(x, y, NodeKind::QCurve);
        let ring = vec![
            on(550.0, 250.0),
            off(550.0, 512.0),
            on(300.0, 512.0),
            off(50.0, 512.0),
            on(50.0, 250.0),
            off(50.0, -12.0),
            on(300.0, -12.0),
            off(550.0, -12.0),
        ];
        font.glyph_mut("o")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(ModelPath::new(true, ring))];
        font.glyph_mut("x")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(ModelPath::rect(50.0, 0.0, 450.0, 500.0))];
        font.glyph_mut("H")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(ModelPath::rect(50.0, 0.0, 550.0, 700.0))];
        font.add_glyph("eacute", vec![0xE9], 600.0)?;
        font.glyph_mut("eacute")?.layer_mut("m01").unwrap().shapes = vec![Shape::Component(Component::new("x", 30.0, 0.0))];
        Ok(())
    })
    .unwrap();
    s
}

/// A folder of the test's own with the unhinted export `Plain.ttf`.
fn fixture(tag: &str) -> (Session, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-autohint-tt-font-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = session();
    let r = s.execute("file.exportStatic", &json!({"outlines": "truetype", "autohint": false, "removeOverlap": false, "timestamp": 0})).unwrap();
    let bytes = base64::engine::general_purpose::STANDARD.decode(r["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap()).unwrap();
    let plain = dir.join("Plain.ttf");
    std::fs::write(&plain, bytes).unwrap();
    (s, dir, plain)
}

fn run(s: &mut Session, p: Value) -> Value {
    s.execute("autohint.tt.runFont", &p).unwrap_or_else(|e| panic!("autohint.tt.runFont: {e}"))
}

fn tables(path: &Path) -> SfntFont {
    glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).unwrap()
}

fn listed<'a>(r: &'a Value, key: &str) -> Vec<&'a str> {
    r[key].as_array().unwrap().iter().map(|h| h["glyph"].as_str().unwrap()).collect()
}

/// The lowest and highest y drawn, in pixels.
#[derive(Default)]
struct Extent(Option<(f32, f32)>);

impl Extent {
    fn add(&mut self, y: f32) {
        self.0 = Some(self.0.map_or((y, y), |(lo, hi)| (lo.min(y), hi.max(y))));
    }
}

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

/// Where the font's own programs put the lowest and highest point of `ch` at `ppem`.
fn hinted_extent(path: &Path, ch: char, ppem: u16) -> (f32, f32) {
    let bytes = std::fs::read(path).unwrap();
    let font = FontRef::new(&bytes).unwrap();
    let outlines = font.outline_glyphs();
    let target = Target::Smooth { mode: SmoothMode::Normal, symmetric_rendering: true, preserve_linear_metrics: false };
    let options = HintingOptions { engine: Engine::Interpreter, target };
    let instance = HintingInstance::new(&outlines, Size::new(f32::from(ppem)), LocationRef::default(), options).unwrap();
    let mut e = Extent::default();
    outlines.get(font.charmap().map(ch).unwrap()).unwrap().draw(DrawSettings::hinted(&instance, true), &mut e).unwrap();
    e.0.unwrap()
}

#[test]
fn autohint_tt_run_font_hints_a_ttf_on_its_own_points() {
    let (mut s, dir, plain) = fixture("run");
    let before = std::fs::read(&plain).unwrap();
    let r = run(&mut s, json!({"font": plain}));
    let output = dir.join("Plain.autohinted.ttf");
    assert_eq!((&r["output"], &r["written"]), (&json!(output), &json!(true)), "{r}");
    let hinted = listed(&r, "hinted");
    assert!(["x", "H", "o"].iter().all(|g| hinted.contains(g)) && !hinted.contains(&"eacute"), "{r}");
    assert!(listed(&r, "skipped").contains(&"eacute"), "{r}");
    assert_eq!(
        r["zones"],
        json!([
            {"name": "baseline", "position": 0.0, "size": -12.0},
            {"name": "xHeight", "position": 500.0, "size": 12.0},
            {"name": "capHeight", "position": 700.0, "size": 1.0},
        ])
    );
    assert_eq!(std::fs::read(&plain).unwrap(), before, "the input is left as it was");

    let (old, new) = (tables(&plain), tables(&output));
    let outlines = tt_outlines(&old).unwrap();
    assert_eq!(tt_outlines(&new).unwrap(), outlines, "every point keeps its place and number");
    assert!(outlines.contains(&TtOutline::Composite));
    for (tag, data) in &old.tables {
        if ![b"glyf", b"loca", b"head", b"maxp", b"gasp"].contains(&tag) {
            assert_eq!(new.get(*tag), Some(data.as_slice()), "{}", String::from_utf8_lossy(tag));
        }
    }

    for ppem in 9..=30u16 {
        for (ch, steps) in [('x', 1.0), ('H', 1.0), ('o', 2.0)] {
            // A round extreme overshoots its row by half a pixel where the zone's size asks for it.
            let (lo, hi) = hinted_extent(&output, ch, ppem);
            for y in [lo * steps, hi * steps] {
                assert!((y - y.round()).abs() < 0.04, "{ch} at {ppem} PPM: an extreme at {} is off the pixel grid", y / steps);
            }
        }
        assert_eq!(hinted_extent(&output, 'é', ppem), hinted_extent(&output, 'x', ppem), "{ppem} PPM: the composite draws its hinted component");
    }

    // Hinting the result again gives the same file.
    let again = dir.join("Again.ttf");
    run(&mut s, json!({"font": output, "output": again}));
    assert_eq!(std::fs::read(&again).unwrap(), std::fs::read(&output).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn autohint_tt_run_font_takes_a_selection_and_given_zones() {
    let (mut s, dir, plain) = fixture("select");
    let (full, part) = (dir.join("Full.ttf"), dir.join("Part.ttf"));
    let r = run(&mut s, json!({"font": plain, "output": part, "glyphs": ["x", "H"], "excludeGlyphs": ["H"]}));
    assert_eq!(listed(&r, "hinted"), ["x"], "{r}");
    let warnings = r["warnings"].to_string();
    assert!(!warnings.contains("not selected"), "no other glyph had a program: {warnings}");

    // With other zones the font programs change, so the programs left would call into the wrong ones.
    run(&mut s, json!({"font": plain, "output": full}));
    let zones = json!([{"name": "xHeight", "position": 480, "size": 40}, {"position": 0, "size": -20}]);
    let r = run(&mut s, json!({"font": full, "output": part, "glyphs": ["x"], "zones": zones, "stems": [{"width": 80}]}));
    assert_eq!((&r["zones"][0]["position"], &r["zones"][1]["name"]), (&json!(480.0), &json!("zone 2")), "{r}");
    let warnings = r["warnings"].to_string();
    assert!(warnings.contains("lost their programs") && warnings.contains("`H`"), "{warnings}");
    // With the same zones they stay.
    let r = run(&mut s, json!({"font": full, "output": part, "glyphs": ["x"]}));
    assert!(r["warnings"].to_string().contains("keep the programs"), "{r}");
    assert_eq!(std::fs::read(&part).unwrap(), std::fs::read(&full).unwrap());

    let r = run(&mut s, json!({"font": plain, "output": dir.join("Dry.ttf"), "dryRun": true}));
    assert_eq!(r["written"], json!(false));
    assert!(!dir.join("Dry.ttf").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn autohint_tt_run_font_applies_the_ttfautohint_options() {
    let (mut s, dir, plain) = fixture("options");
    let out = dir.join("Out.ttf");
    let version = |path: &Path| -> String {
        let bytes = std::fs::read(path).unwrap();
        let font = FontRef::new(&bytes).unwrap();
        font.localized_strings(skrifa::string::StringId::VERSION_STRING).english_or_first().unwrap().to_string()
    };

    let options = "--detailed-info --ttfa-table --hinting-limit=100 --adjust-subglyphs";
    let r = run(&mut s, json!({"font": plain, "output": out, "options": options, "controlInstructions": "x nodir 0"}));
    assert_eq!(r["ignoredOptions"], json!(["adjust-subglyphs"]));
    assert!(version(&out).starts_with(&version(&plain)) && version(&out).contains("--hinting-limit=100"), "{}", version(&out));
    let ttfa = String::from_utf8(tables(&out).get(*b"TTFA").unwrap().to_vec()).unwrap();
    assert!(ttfa.contains("--ttfa-table") && ttfa.ends_with("x nodir 0"), "{ttfa}");

    // Hint Composites writes the composite as contours, hinted as one outline.
    let r = run(&mut s, json!({"font": plain, "output": out, "options": "--composites"}));
    assert!(listed(&r, "hinted").contains(&"eacute"), "{r}");
    assert!(!tt_outlines(&tables(&out)).unwrap().contains(&TtOutline::Composite));

    // Dehint takes the hinting off again.
    run(&mut s, json!({"font": plain, "output": out}));
    let bare = dir.join("Bare.ttf");
    let r = run(&mut s, json!({"font": out, "output": bare, "options": "--dehint"}));
    assert!(listed(&r, "hinted").is_empty(), "{r}");
    let (bare, plain) = (tables(&bare), tables(&plain));
    assert!([*b"cvt ", *b"fpgm", *b"prep"].iter().all(|t| bare.get(*t).is_none()));
    assert_eq!(tt_outlines(&bare).unwrap(), tt_outlines(&plain).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn autohint_tt_run_font_writes_a_woff2_for_a_woff2() {
    let (mut s, dir, plain) = fixture("woff2");
    s.execute("woff.compress", &json!({"font": plain, "format": "woff2", "outputDir": dir})).unwrap();
    let r = run(&mut s, json!({"font": dir.join("Plain.woff2")}));
    let output = dir.join("Plain.autohinted.woff2");
    assert_eq!(r["output"], json!(output), "{r}");
    let bytes = std::fs::read(&output).unwrap();
    assert_eq!(&bytes[..4], b"wOF2");
    let font = glyphcraft_decompile::to_sfnt(&bytes).unwrap();
    assert!(glyphcraft_tables::read(&font, 0).unwrap().get(*b"fpgm").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn autohint_tt_run_font_refusals_write_nothing() {
    let (mut s, dir, plain) = fixture("refuse");
    let write = |name: &str, font: &SfntFont| {
        let path = dir.join(name);
        std::fs::write(&path, glyphcraft_tables::write(font, &WriteOptions::default()).unwrap()).unwrap();
        path
    };
    let restricted =
        patch_table(&tables(&plain), &PatchOptions { table: *b"OS/2", fields: vec![("fsType".into(), PatchValue::Number(2.0))] }).unwrap();
    let restricted = write("Restricted.ttf", &restricted);
    let mut variable = tables(&plain);
    variable.insert(*b"gvar", vec![0; 20]);
    let variable = write("Variable.ttf", &variable);
    let r = s.execute("file.exportStatic", &json!({"outlines": "cff", "autohint": false, "timestamp": 0})).unwrap();
    let otf = dir.join("Plain.otf");
    std::fs::write(&otf, base64::engine::general_purpose::STANDARD.decode(r["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap()).unwrap())
        .unwrap();

    let out = dir.join("Out.ttf");
    for (bad, why) in [
        (json!({"font": restricted}), "--ignore-restrictions"),
        (json!({"font": variable}), "variable"),
        (json!({"font": otf}), "glyf"),
        (json!({"font": plain, "glyphs": ["nope"]}), "nope"),
        (json!({"font": plain, "options": "--frobnicate"}), "frobnicate"),
        (json!({"font": plain, "controlInstructions": "x sideways 3"}), "control instructions"),
        (json!({"font": plain, "zones": [{"position": 500, "size": 0}]}), "size"),
        (json!({"font": plain, "zones": [{"position": 1e9, "size": 1}]}), "position"),
        (json!({"font": plain, "stems": [{"width": -80}]}), "width"),
        (json!({"font": plain, "stems": 80}), "stems"),
    ] {
        let mut p = bad.clone();
        p["output"] = json!(out);
        let e = s.execute("autohint.tt.runFont", &p).unwrap_err().to_string();
        assert!(e.contains(why), "{bad}: {e}");
        assert!(!out.exists(), "{bad}");
    }
    run(&mut s, json!({"font": restricted, "output": out, "options": "--ignore-restrictions"}));
    assert!(out.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
