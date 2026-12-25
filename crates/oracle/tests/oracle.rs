//! Opt-in tests that run the reference compilers: `cargo test -p glyphcraft-oracle --features
//! oracle`. Each test skips, with a message, when its tool is not installed.
#![cfg(feature = "oracle")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_compile::{Options, compile};
use glyphcraft_engine::io::{SaveFormat, open, save};
use glyphcraft_model::{Font, Path as Contour, Shape};
use glyphcraft_oracle::{AllowList, Flavour, Hint, Oracle, Ours, OursError, Outcome, Settings, Status, check};

fn sample() -> Font {
    let mut f = Font::new("Oracle Fixture");
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Contour::rect(60.0, 0.0, 560.0, 700.0)));
    f.glyph_mut("H").unwrap().layers[0].shapes.push(Shape::Path(Contour::rect(80.0, 0.0, 520.0, 700.0)));
    f
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-oracle-it-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tool(oracle: Oracle) -> Option<PathBuf> {
    let found = glyphcraft_oracle::tools::locate(oracle, None);
    if found.is_none() {
        eprintln!("skipped: {} is not installed ({})", oracle.name(), oracle.install_hint());
    }
    found
}

fn settings(oracle: Oracle, flavour: Flavour, tool: PathBuf) -> Settings {
    Settings {
        oracle,
        flavour,
        tool,
        timestamp: glyphcraft_oracle::DEFAULT_TIMESTAMP,
        timeout: glyphcraft_oracle::DEFAULT_TIMEOUT,
        keep: None,
        shown: 20,
        allow: AllowList::builtin().unwrap(),
        options: Default::default(),
    }
}

/// GlyphCraft's side: the saved source read back and compiled, as the CLI does it.
fn ours(path: &Path, oracle: Oracle, flavour: Flavour) -> Result<Ours, OursError> {
    let (font, warnings) = open(path, None).map_err(|e| OursError::Failed(e.to_string()))?;
    let hint = Hint { family: font.family_name.clone(), style: font.default_master().unwrap().name.clone() };
    let outlines = match flavour {
        Flavour::TrueType => glyphcraft_compile::Flavour::TrueType,
        Flavour::Cff => glyphcraft_compile::Flavour::Cff,
    };
    // Both reference compilers write overlapping components as they are.
    let components = glyphcraft_compile::components_opt::ComponentOptions { leave_overlapping: true, ..Default::default() };
    let options =
        Options { timestamp: glyphcraft_oracle::DEFAULT_TIMESTAMP, remove_overlap: oracle.removes_overlaps(), components, ..Default::default() };
    let compiled = compile(&font, &font.default_target().unwrap(), outlines, &options).map_err(|e| OursError::Failed(e.to_string()))?;
    Ok(Ours { bytes: compiled.bytes, warnings, hint })
}

/// What holds today and must keep holding: both builds succeed, the glyph sets agree, and the
/// code points and advances match. Other tables are M2.2's to bring to parity.
fn assert_comparable(oracle: Oracle, source: &Path, label: &str) {
    let Some(tool) = tool(oracle) else { return };
    let report = check(source, label, &settings(oracle, Flavour::TrueType, tool), || ours(source, oracle, Flavour::TrueType));
    eprintln!("{}", glyphcraft_oracle::render(&report));
    assert_eq!(report.outcome, Outcome::Compared, "{:?}", report.messages);
    assert!(report.source_reading.is_empty(), "{:?}", report.source_reading);
    let status = |tag: &str| report.tables.iter().find(|t| t.tag == tag).map(|t| t.status);
    assert!(matches!(status("cmap"), Some(Status::Identical | Status::Equivalent)));
    let hmtx = report.tables.iter().find(|t| t.tag == "hmtx").unwrap();
    assert!(hmtx.differences.iter().all(|d| !d.key.ends_with("advance")), "{hmtx:?}");
    for tag in ["head", "hhea", "maxp", "OS/2", "name", "post", "glyf"] {
        assert!(status(tag).is_some(), "no {tag}");
    }
}

#[test]
fn fontc_builds_a_glyphs_source_we_can_compare() {
    let dir = temp("fontc-glyphs");
    let path = dir.join("Fixture.glyphs");
    save(&sample(), &path, SaveFormat::Glyphs).unwrap();
    assert_comparable(Oracle::Fontc, &path, "Fixture.glyphs");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fontc_builds_a_ufo_we_can_compare() {
    let dir = temp("fontc-ufo");
    let path = dir.join("Fixture.ufo");
    save(&sample(), &path, SaveFormat::Ufo).unwrap();
    assert_comparable(Oracle::Fontc, &path, "Fixture.ufo");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fontmake_builds_a_glyphs_source_we_can_compare() {
    let dir = temp("fontmake-glyphs");
    let path = dir.join("Fixture.glyphs");
    save(&sample(), &path, SaveFormat::Glyphs).unwrap();
    assert_comparable(Oracle::Fontmake, &path, "Fixture.glyphs");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fontmake_and_glyphcraft_build_the_same_cff_outlines() {
    let Some(tool) = tool(Oracle::Fontmake) else { return };
    let dir = temp("fontmake-cff");
    let path = dir.join("Fixture.glyphs");
    save(&sample(), &path, SaveFormat::Glyphs).unwrap();
    let report = check(&path, "Fixture.glyphs", &settings(Oracle::Fontmake, Flavour::Cff, tool), || ours(&path, Oracle::Fontmake, Flavour::Cff));
    eprintln!("{}", glyphcraft_oracle::render(&report));
    assert_eq!(report.outcome, Outcome::Compared, "{:?}", report.messages);
    let status = |tag: &str| report.tables.iter().find(|t| t.tag == tag).map(|t| t.status);
    // Decoded outlines within half a unit; the table's bytes are the reference's too.
    assert_eq!(status("CFF "), Some(Status::Identical));
    for tag in ["maxp", "hmtx", "post", "cmap"] {
        assert!(matches!(status(tag), Some(Status::Identical | Status::Equivalent)), "{tag}: {:?}", status(tag));
    }
    assert_eq!(status("glyf"), None, "no TrueType outlines");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs `tool` with `args`, which must write `out`, and returns the bytes.
fn reference(tool: &Path, args: &[&std::ffi::OsStr], out: &Path) -> Vec<u8> {
    let run = std::process::Command::new(tool).args(args).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    std::fs::read(out).unwrap()
}

/// Each glyph of `bytes` by name as `glyf` stores it: the contour ends with the points and their
/// flag bits on-curve and cubic, or the components with their offsets.
#[derive(Debug, PartialEq)]
enum Stored {
    Empty,
    Simple(Vec<u16>, Vec<(i16, i16, bool, bool)>),
    Composite(Vec<(String, i16, i16)>),
}

fn stored(bytes: &[u8]) -> std::collections::BTreeMap<String, Stored> {
    use skrifa::raw::TableProvider;
    use skrifa::raw::tables::glyf::{Anchor, Glyph};
    use skrifa::raw::types::{GlyphId, GlyphId16};
    let font = skrifa::FontRef::new(bytes).unwrap();
    let (loca, glyf, post) = (font.loca(None).unwrap(), font.glyf().unwrap(), font.post().unwrap());
    let name = |g: GlyphId16| post.glyph_name(g).unwrap().to_string();
    let count = font.maxp().unwrap().num_glyphs();
    (0..count)
        .map(|i| {
            let shape = match loca.get_glyf(GlyphId::from(i), &glyf).unwrap() {
                None => Stored::Empty,
                Some(Glyph::Simple(g)) => {
                    // The reader keeps the on-curve bit only; the flags start the glyph's data.
                    let (mut cubic, mut data) = (Vec::new(), g.glyph_data().iter());
                    while cubic.len() < g.num_points() {
                        let flag = *data.next().unwrap();
                        let times = if flag & 0x08 != 0 { usize::from(*data.next().unwrap()) + 1 } else { 1 };
                        cubic.extend(std::iter::repeat_n(flag & 0x80 != 0, times));
                    }
                    let points = g.points().zip(cubic).map(|(p, cubic)| (p.x, p.y, p.on_curve, cubic)).collect();
                    Stored::Simple(g.end_pts_of_contours().iter().map(|e| e.get()).collect(), points)
                }
                Some(Glyph::Composite(g)) => Stored::Composite(
                    g.components()
                        .map(|c| match c.anchor {
                            Anchor::Offset { x, y } => (name(c.glyph), x, y),
                            Anchor::Point { .. } => panic!("a point anchor"),
                        })
                        .collect(),
                ),
            };
            (name(GlyphId16::new(i)), shape)
        })
        .collect()
}

/// `sample` with a bowl in `D` whose first curve one quadratic curve replaces.
fn curved() -> Font {
    use glyphcraft_model::{Node, NodeKind};
    let mut f = sample();
    let n = |x: f64, y: f64, kind| Node::new(x, y, kind);
    let nodes = vec![
        n(0.0, 0.0, NodeKind::Line),
        n(200.0, 20.0, NodeKind::OffCurve),
        n(400.0, 20.0, NodeKind::OffCurve),
        n(600.0, 0.0, NodeKind::Curve),
        n(620.0, 380.0, NodeKind::OffCurve),
        n(380.0, 700.0, NodeKind::OffCurve),
        n(0.0, 700.0, NodeKind::Curve),
    ];
    f.glyph_mut("D").unwrap().layers[0].shapes.push(Shape::Path(Contour::new(true, nodes)));
    f
}

#[test]
fn fontmake_writes_the_same_cubic_curves_into_glyf() {
    use glyphcraft_compile::outline::CurveMode;
    use skrifa::raw::TableProvider;
    let Some(tool) = tool(Oracle::Fontmake) else { return };
    let dir = temp("cubic-glyf");
    let path = dir.join("Fixture.ufo");
    save(&curved(), &path, SaveFormat::Ufo).unwrap();
    let (font, _) = open(&path, None).unwrap();
    for mode in [CurveMode::Mixed, CurveMode::KeepCubic] {
        let out = dir.join(format!("{}.ttf", mode.name()));
        let args = ["-u".as_ref(), path.as_os_str(), "-o".as_ref(), "ttf".as_ref(), "--keep-overlaps".as_ref(), "--ttf-curves".as_ref()];
        let args = [&args[..], &[mode.name().as_ref(), "--output-path".as_ref(), out.as_os_str()]].concat();
        let theirs = reference(&tool, &args, &out);
        let options = Options { remove_overlap: false, drop_implied_on_curves: false, curves: mode, ..Default::default() };
        let ours = compile(&font, &font.default_target().unwrap(), glyphcraft_compile::Flavour::TrueType, &options).unwrap().bytes;
        assert_eq!(stored(&ours).get("D"), stored(&theirs).get("D"), "{}", mode.name());
        for bytes in [&ours, &theirs] {
            assert_eq!(skrifa::FontRef::new(bytes).unwrap().head().unwrap().glyph_data_format(), 1, "{}", mode.name());
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fontc_splits_a_mixed_glyph_alike() {
    let Some(tool) = tool(Oracle::Fontc) else { return };
    let dir = temp("split-mixed");
    let path = dir.join("Fixture.ufo");
    let mut f = curved();
    f.glyph_mut("H").unwrap().layers[0].shapes.push(Shape::Component(glyphcraft_model::Component::new("A", 500.0, 10.0)));
    save(&f, &path, SaveFormat::Ufo).unwrap();
    let (font, _) = open(&path, None).unwrap();
    let (out, build) = (dir.join("fontc.ttf"), dir.join("fontc-build"));
    let args =
        ["--prefer-simple-glyphs".as_ref(), "false".as_ref(), "-b".as_ref(), build.as_os_str(), "-o".as_ref(), out.as_os_str(), path.as_os_str()];
    let theirs = reference(&tool, &args, &out);
    let components = glyphcraft_compile::components_opt::ComponentOptions { split_mixed: true, leave_overlapping: true, ..Default::default() };
    let options = Options { remove_overlap: false, components, ..Default::default() };
    let ours = compile(&font, &font.default_target().unwrap(), glyphcraft_compile::Flavour::TrueType, &options).unwrap().bytes;
    let (ours, theirs) = (stored(&ours), stored(&theirs));
    assert_eq!(ours.keys().collect::<Vec<_>>(), theirs.keys().collect::<Vec<_>>());
    for name in ["H", "H.0"] {
        assert_eq!(ours.get(name), theirs.get(name), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
