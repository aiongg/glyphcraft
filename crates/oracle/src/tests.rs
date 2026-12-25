//! Tests of the comparison logic on fonts built in code, and of the tool runner with stand-in
//! tools. Nothing here needs a reference compiler.

use std::path::{Path, PathBuf};

use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{Font, Path as Contour, PerAxis, Shape};

use super::*;
use crate::outline::{Match, Segment};

pub(crate) fn sample() -> Font {
    let mut f = Font::new("Oracle Test");
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Contour::rect(60.0, 0.0, 560.0, 700.0)));
    f.glyph_mut("B").unwrap().layers[0].shapes.push(Shape::Path(Contour::rect(80.0, 0.0, 500.0, 700.0)));
    f
}

/// `f` compiled with its contours as drawn (overlap removal would also fix their direction).
pub(crate) fn build(f: &Font, timestamp: i64) -> Vec<u8> {
    compile_ttf(f, &Options { timestamp, remove_overlap: false, ..Default::default() }).unwrap().bytes
}

pub(crate) fn table<'a>(c: &'a compare::Comparison, tag: &str) -> &'a TableResult {
    c.tables.iter().find(|t| t.tag == tag).unwrap_or_else(|| panic!("no {tag} in {:?}", c.tables))
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-oracle-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_same_font_built_twice_is_identical_whatever_the_timestamp() {
    let c = compare::compare(&build(&sample(), 0), &build(&sample(), 1_700_000_000)).unwrap();
    assert!(c.source_reading.is_empty());
    for t in &c.tables {
        assert_eq!(t.status, Status::Identical, "{t:?}");
    }
    for tag in ["head", "hhea", "maxp", "OS/2", "hmtx", "cmap", "name", "post", "glyf", "loca"] {
        table(&c, tag);
    }
}

#[test]
fn a_changed_advance_is_a_keyed_difference() {
    let mut f = sample();
    f.glyph_mut("A").unwrap().layers[0].width = 640.0;
    let c = compare::compare(&build(&f, 0), &build(&sample(), 0)).unwrap();
    let hmtx = table(&c, "hmtx");
    assert_eq!(hmtx.status, Status::Different);
    assert_eq!(hmtx.differences, vec![Difference { key: "hmtx A advance".into(), ours: "640".into(), theirs: "600".into() }]);
    assert_eq!(table(&c, "cmap").status, Status::Identical);
}

#[test]
fn a_contour_starting_elsewhere_is_equivalent_and_a_reversed_one_is_not() {
    let mut rotated = sample();
    let mut r = Contour::rect(60.0, 0.0, 560.0, 700.0);
    r.nodes.rotate_left(2);
    rotated.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(r)];
    let c = compare::compare(&build(&rotated, 0), &build(&sample(), 0)).unwrap();
    assert_eq!(table(&c, "glyf").status, Status::Equivalent, "{:?}", table(&c, "glyf"));

    let mut reversed = sample();
    let mut r = Contour::rect(60.0, 0.0, 560.0, 700.0);
    r.nodes.reverse();
    reversed.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(r)];
    let c = compare::compare(&build(&reversed, 0), &build(&sample(), 0)).unwrap();
    let glyf = table(&c, "glyf");
    assert_eq!(glyf.status, Status::Different);
    assert_eq!(glyf.differences.len(), 1);
    assert_eq!(glyf.differences[0].key, "glyf A outline");
    assert!(glyf.differences[0].theirs.contains("opposite direction"), "{glyf:?}");
}

#[test]
fn glyph_set_and_order_differences_are_source_reading_findings() {
    let mut fewer = sample();
    fewer.remove_glyph("z").unwrap();
    let c = compare::compare(&build(&fewer, 0), &build(&sample(), 0)).unwrap();
    assert_eq!(c.source_reading.len(), 1);
    assert_eq!(c.source_reading[0].kind, FindingKind::GlyphSet);
    assert!(c.source_reading[0].message.contains("1 only in the reference's (z)"), "{:?}", c.source_reading);
    // Per-glyph tables compare the glyphs both fonts have: the outlines still agree.
    assert_ne!(table(&c, "glyf").status, Status::Different);

    let mut moved = sample();
    let b = moved.glyphs.remove("B").unwrap();
    moved.glyphs.push((*b).clone());
    let c = compare::compare(&build(&moved, 0), &build(&sample(), 0)).unwrap();
    assert_eq!(c.source_reading.len(), 1);
    assert_eq!(c.source_reading[0].kind, FindingKind::GlyphOrder);
    // Glyphs are matched by name, so the moved glyph's metrics and code point still agree.
    assert_ne!(table(&c, "hmtx").status, Status::Different);
    assert_ne!(table(&c, "cmap").status, Status::Different);
}

#[test]
fn glyphs_named_differently_are_compared_by_id_and_reported_by_post() {
    let mut ours = sample();
    ours.glyph_mut("B").unwrap().info.production = Some("Bprod".into());
    ours.glyph_mut("B").unwrap().layers[0].width = 640.0;
    let c = compare::compare(&build(&ours, 0), &build(&sample(), 0)).unwrap();
    assert!(c.source_reading.is_empty(), "{:?}", c.source_reading);
    let post = table(&c, "post");
    assert_eq!(post.differences, vec![Difference { key: "post glyphName Bprod".into(), ours: "Bprod".into(), theirs: "B".into() }]);
    // The glyph is still compared, under our name, and its code point still maps to it.
    assert_eq!(table(&c, "hmtx").differences, vec![Difference { key: "hmtx Bprod advance".into(), ours: "640".into(), theirs: "600".into() }]);
    assert_eq!(table(&c, "cmap").status, Status::Identical);
}

#[test]
fn a_changed_code_point_shows_in_cmap_as_a_mapping() {
    let mut f = sample();
    f.glyph_mut("B").unwrap().unicodes.push(0x00DF);
    let c = compare::compare(&build(&f, 0), &build(&sample(), 0)).unwrap();
    let cmap = table(&c, "cmap");
    assert_eq!(cmap.status, Status::Different);
    assert_eq!(cmap.differences, vec![Difference { key: "cmap U+00DF".into(), ours: "B".into(), theirs: "unmapped".into() }]);
}

#[test]
fn name_and_os2_differences_are_named_by_record_and_field() {
    let mut f = sample();
    f.family_name = "Other Family".into();
    let c = compare::compare(&build(&f, 0), &build(&sample(), 0)).unwrap();
    let name = table(&c, "name");
    assert_eq!(name.status, Status::Different);
    assert!(name.differences.iter().any(|d| d.key == "name 3/1/0x0409/1" && d.ours == "Other Family" && d.theirs == "Oracle Test"), "{name:?}");
}

#[test]
fn the_reference_tool_stamp_is_not_part_of_the_version_string() {
    assert_eq!(compare::strip_tool_stamp("Version 1.000;fontc 1.0.0"), ("Version 1.000", true));
    assert_eq!(compare::strip_tool_stamp("Version 1.000;Development"), ("Version 1.000;Development", false));
    assert_eq!(compare::strip_tool_stamp("Version 1.000"), ("Version 1.000", false));
}

#[test]
fn unreadable_and_truncated_fonts_are_errors_not_panics() {
    let good = build(&sample(), 0);
    assert!(compare::compare(&[], &good).is_err());
    assert!(compare::compare(&good, b"not a font").is_err());
    for cut in (0..good.len()).step_by(37) {
        let _ = compare::compare(good.get(..cut).unwrap(), &good);
    }
    // Flipped bytes in table data: whatever the outcome, no panic.
    for at in (12..good.len()).step_by(53) {
        let mut bad = good.clone();
        bad[at] ^= 0xA5;
        let _ = compare::compare(&bad, &good);
    }
}

fn line(x: f32, y: f32) -> Segment {
    Segment::Line([x, y])
}

fn outline(contours: Vec<Vec<Segment>>) -> outline::Outline {
    outline::Outline { contours }
}

#[test]
fn outlines_match_within_half_a_unit_from_any_start_point() {
    let square = vec![line(100.0, 0.0), line(100.0, 100.0), line(0.0, 100.0), line(0.0, 0.0)];
    let a = outline(vec![square.clone()]);
    assert_eq!(outline::compare(&a, &a), Match::Same);
    let mut shifted = square.clone();
    shifted.rotate_left(1);
    assert_eq!(outline::compare(&a, &outline(vec![shifted])), Match::Rotated);
    let near = vec![line(100.4, 0.0), line(100.0, 100.0), line(0.0, 100.0), line(0.0, 0.0)];
    assert_eq!(outline::compare(&a, &outline(vec![near])), Match::Same);
    let far = vec![line(100.6, 0.0), line(100.0, 100.0), line(0.0, 100.0), line(0.0, 0.0)];
    assert!(matches!(outline::compare(&a, &outline(vec![far])), Match::Different { .. }));
    assert!(matches!(outline::compare(&a, &outline(vec![])), Match::Different { .. }));
}

#[test]
fn a_reversed_curved_contour_is_reported_as_a_direction_difference() {
    let curvy = vec![
        Segment::Quad([50.0, -20.0], [100.0, 0.0]),
        Segment::Cubic([120.0, 30.0], [120.0, 70.0], [100.0, 100.0]),
        line(0.0, 100.0),
        line(0.0, 0.0),
    ];
    // The same contour drawn backwards from the origin.
    let back = vec![
        line(0.0, 100.0),
        line(100.0, 100.0),
        Segment::Cubic([120.0, 70.0], [120.0, 30.0], [100.0, 0.0]),
        Segment::Quad([50.0, -20.0], [0.0, 0.0]),
    ];
    match outline::compare(&outline(vec![curvy]), &outline(vec![back])) {
        Match::Different { theirs, .. } => assert!(theirs.contains("opposite direction"), "{theirs}"),
        other => panic!("expected a direction difference, got {other:?}"),
    }
}

#[test]
fn the_allow_list_accepts_a_table_only_when_every_difference_is_listed() {
    let allow = AllowList::parse(
        r#"
        [[allow]]
        table = "OS/2"
        key = "OS/2.usMaxContext"
        reason = "layout"

        [[allow]]
        table = "name"
        key = "name 3/1/0x0409/*"
        oracle = "fontmake"
        source = "only/here"
        reason = "names"
        "#,
    )
    .unwrap();
    let d = |key: &str| Difference { key: key.into(), ours: "a".into(), theirs: "b".into() };
    let t = |tag: &str, diffs: Vec<Difference>| TableResult {
        tag: tag.into(),
        status: Status::Different,
        count: diffs.len(),
        differences: diffs,
        note: None,
        allowed: Vec::new(),
        allowed_entries: Vec::new(),
        glyphs: None,
    };
    let mut tables = vec![t("OS/2", vec![d("OS/2.usMaxContext")]), t("name", vec![d("name 3/1/0x0409/5")]), t("hhea", vec![d("hhea.ascender")])];
    apply_allow(&mut tables, &allow, "fontmake", "x/only/here/a.glyphs");
    assert_eq!((tables[0].status, tables[0].allowed.clone()), (Status::Allowed, vec!["layout".to_string()]));
    assert_eq!(tables[1].status, Status::Allowed);
    assert_eq!(tables[2].status, Status::Different);

    // The oracle and the source restrict an entry.
    let mut tables = vec![t("name", vec![d("name 3/1/0x0409/5")]), t("OS/2", vec![d("OS/2.usMaxContext"), d("OS/2.fsType")])];
    apply_allow(&mut tables, &allow, "fontc", "x/only/here/a.glyphs");
    assert_eq!(tables[0].status, Status::Different);
    assert_eq!(tables[1].status, Status::Different);
    assert_eq!(tables[1].differences, vec![d("OS/2.fsType")]);
}

#[test]
fn the_built_in_allow_list_reads_and_every_entry_has_a_reason() {
    let list = AllowList::builtin().unwrap();
    assert!(list.entries.iter().all(|e| !e.reason.trim().is_empty()));
    assert!(AllowList::parse("[[allow]]\ntable = \"head\"\nkey = \"head.flags\"\nreason = \" \"\n").is_err());
    assert!(AllowList::parse("[[allow]]\ntable = \"head\"\nkey = \"head.flags\"\n").is_err());
    assert!(AllowList::parse("[[allow]]\ntable = \"head\"\nkey = \"x\"\nreason = \"r\"\nextra = 1\n").is_err());
}

#[test]
fn the_first_designspace_source_skips_layer_sources() {
    let xml = r#"<?xml version="1.0"?>
<designspace format="5.0">
  <axes><axis tag="wght" name="Weight" minimum="400" maximum="700" default="400"/></axes>
  <sources>
    <source filename="Light.ufo" layer="support" name="layer"/>
    <source name='main' filename='A &amp; B.ufo'>
      <location/>
    </source>
    <source filename="Bold.ufo"/>
  </sources>
</designspace>"#;
    assert_eq!(tools::first_source_filename(xml).as_deref(), Some("A & B.ufo"));
    assert_eq!(tools::first_source_filename("<designspace><sources></sources></designspace>"), None);
    assert_eq!(tools::first_source_filename("<sources><source/></sources>"), None);
    assert_eq!(tools::first_source_filename(""), None);
}

#[test]
fn the_comparison_set_is_found_by_extension_without_entering_sources() {
    let root = temp("corpus");
    let data = root.join("fontc/resources/testdata");
    std::fs::create_dir_all(data.join("glyphs3")).unwrap();
    std::fs::create_dir_all(data.join("A.ufo/glyphs")).unwrap();
    std::fs::write(data.join("A.ufo/glyphs/inner.glyphs"), "").unwrap();
    std::fs::create_dir_all(data.join("P.glyphspackage")).unwrap();
    std::fs::write(data.join("glyphs3/b.glyphs"), "").unwrap();
    std::fs::write(data.join("c.designspace"), "").unwrap();
    std::fs::write(data.join("notes.txt"), "").unwrap();
    let found = corpus::discover(&root).unwrap();
    let rel: Vec<String> = found.iter().map(|p| p.strip_prefix(&data).unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(rel, vec!["A.ufo", "P.glyphspackage", "c.designspace", "glyphs3/b.glyphs"]);
    assert!(corpus::discover(&root.join("nothing")).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_tool_is_found_only_where_it_exists() {
    let dir = temp("locate");
    assert_eq!(tools::locate(Oracle::Fontc, Some(&dir.join("missing"))), None);
    let fake = dir.join("fontc");
    std::fs::write(&fake, "").unwrap();
    assert_eq!(tools::locate(Oracle::Fontc, Some(&fake)), Some(fake));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn colour_sequences_are_removed_from_tool_logs() {
    assert_eq!(tools::strip_ansi("\u{1b}[1;31mERROR\u{1b}[0m bad"), "ERROR bad");
    assert_eq!(tools::strip_ansi("plain"), "plain");
    assert_eq!(tools::strip_ansi("cut \u{1b}["), "cut ");
}

#[test]
fn a_summary_counts_tables_over_compared_sources() {
    let t = |tag: &str, status| TableResult {
        tag: tag.into(),
        status,
        differences: Vec::new(),
        count: 0,
        note: None,
        allowed: Vec::new(),
        allowed_entries: Vec::new(),
        glyphs: None,
    };
    let report = |outcome, tables| SourceReport {
        source: "s".into(),
        oracle: Oracle::Fontc,
        flavour: Flavour::TrueType,
        outcome,
        messages: Vec::new(),
        reference: None,
        notes: Vec::new(),
        source_reading: Vec::new(),
        tables,
        glyphcraft_sha256: None,
    };
    let reports = vec![
        report(Outcome::Compared, vec![t("head", Status::Identical), t("GSUB", Status::Skipped)]),
        report(Outcome::Compared, vec![t("head", Status::Different)]),
        report(Outcome::GlyphcraftFailed, vec![]),
    ];
    let s = summarise(&reports);
    assert_eq!((s.sources, s.compared, s.glyphcraft_built), (3, 2, 2));
    let head = &s.tables["head"];
    assert_eq!((head.identical, head.different), (1, 1));
    assert_eq!(s.tables["GSUB"].skipped, 1);
    assert!(render_summary(&s).contains("head"));
}

/// A stand-in reference compiler: a shell script that copies `font` to the path after `-o`.
#[cfg(unix)]
fn fake_tool(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-fontc");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
fn settings(tool: PathBuf, timeout: std::time::Duration) -> Settings {
    Settings {
        oracle: Oracle::Fontc,
        flavour: Flavour::TrueType,
        tool,
        timestamp: DEFAULT_TIMESTAMP,
        timeout,
        keep: None,
        shown: DEFAULT_SHOWN,
        allow: AllowList::default(),
        options: RunOptions::default(),
    }
}

#[cfg(unix)]
#[test]
fn a_run_compares_our_build_with_the_tools_output() {
    let dir = temp("run");
    let reference = dir.join("reference.ttf");
    let mut other = sample();
    other.glyph_mut("A").unwrap().layers[0].width = 650.0;
    std::fs::write(&reference, build(&other, 0)).unwrap();
    let source = dir.join("Test.ufo");
    std::fs::create_dir_all(&source).unwrap();
    // Copy the prepared font to the argument after -o.
    let body = format!("while [ $# -gt 0 ]; do if [ \"$1\" = -o ]; then cp '{}' \"$2\"; exit 0; fi; shift; done; exit 3", reference.display());
    let s = settings(fake_tool(&dir, &body), DEFAULT_TIMEOUT);
    let ours = || Ok(Ours { bytes: build(&sample(), 0), warnings: vec!["a warning".into()], hint: Hint::default() });
    let report = check(&source, "Test.ufo", &s, ours);
    assert_eq!(report.outcome, Outcome::Compared, "{report:?}");
    assert!(report.notes.iter().any(|n| n == "GlyphCraft: a warning"));
    let hmtx = report.tables.iter().find(|t| t.tag == "hmtx").unwrap();
    assert_eq!(hmtx.status, Status::Different);
    assert!(report.has_differences());
    assert!(render(&report).contains("hmtx A advance: 600 | reference: 650"));

    // GlyphCraft failing still tries the reference; GlyphCraft not supporting a flavour is not a failure.
    let report = check(&source, "Test.ufo", &s, || Err(OursError::Failed("broken".into())));
    assert_eq!(report.outcome, Outcome::GlyphcraftFailed);
    assert!(report.reference.is_some());
    let report = check(&source, "Test.ufo", &s, || Err(OursError::Unsupported { message: "later".into(), hint: Hint::default() }));
    assert_eq!(report.outcome, Outcome::NotCompared);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn masters_that_share_a_name_are_compared_with_the_closest() {
    let dir = temp("same-name");
    let mut other = sample();
    other.glyph_mut("A").unwrap().layers[0].width = 650.0;
    let (ours_ttf, other_ttf) = (dir.join("ours.ttf"), dir.join("other.ttf"));
    std::fs::write(&ours_ttf, build(&sample(), 0)).unwrap();
    std::fs::write(&other_ttf, build(&other, 0)).unwrap();
    let source = dir.join("Test.glyphs");
    std::fs::write(&source, "{}").unwrap();
    // fontmake's files for three masters, two of them named Regular: the first master of the
    // name is not the one GlyphCraft compiled.
    let body = format!(
        "while [ $# -gt 0 ]; do if [ \"$1\" = --output-dir ]; then mkdir -p \"$2\"; cp '{o}' \"$2/Fam-Regular.ttf\"; cp '{u}' \"$2/Fam-Regular#1.ttf\"; cp '{o}' \"$2/Fam-Bold.ttf\"; exit 0; fi; shift; done; exit 3",
        o = other_ttf.display(),
        u = ours_ttf.display()
    );
    let mut s = settings(fake_tool(&dir, &body), DEFAULT_TIMEOUT);
    s.oracle = Oracle::Fontmake;
    let hint = Hint { family: "Fam".into(), style: "Regular".into() };
    let report = check(&source, "Test.glyphs", &s, || Ok(Ours { bytes: build(&sample(), 0), warnings: Vec::new(), hint: hint.clone() }));
    assert_eq!(report.outcome, Outcome::Compared, "{report:?}");
    assert!(!report.has_differences(), "{:?}", report.tables);
    assert!(report.reference.as_ref().unwrap().path.ends_with("Fam-Regular#1.ttf"));
    assert!(report.notes.iter().any(|n| n.contains("2 masters share the name")), "{:?}", report.notes);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_failing_or_hanging_tool_is_reported_with_its_log() {
    let dir = temp("fail");
    let source = dir.join("Test.glyphs");
    std::fs::write(&source, "{}").unwrap();
    let ours = || Ok(Ours { bytes: build(&sample(), 0), ..Default::default() });

    let s = settings(fake_tool(&dir, "echo 'something went wrong' >&2; exit 2"), DEFAULT_TIMEOUT);
    let report = check(&source, "Test.glyphs", &s, ours);
    assert_eq!(report.outcome, Outcome::ReferenceFailed);
    assert!(report.messages.iter().any(|m| m.contains("something went wrong")), "{:?}", report.messages);

    let s = settings(fake_tool(&dir, "sleep 5"), std::time::Duration::from_millis(200));
    let report = check(&source, "Test.glyphs", &s, ours);
    assert_eq!(report.outcome, Outcome::ReferenceFailed);
    assert!(report.messages.iter().any(|m| m.contains("was stopped")), "{:?}", report.messages);

    // A tool that succeeds without writing the font.
    let s = settings(fake_tool(&dir, "exit 0"), DEFAULT_TIMEOUT);
    let report = check(&source, "Test.glyphs", &s, ours);
    assert_eq!(report.outcome, Outcome::ReferenceFailed);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_source_the_tools_do_not_read_is_refused() {
    let dir = temp("kind");
    let s = Settings {
        oracle: Oracle::Fontc,
        flavour: Flavour::TrueType,
        tool: dir.join("none"),
        timestamp: 0,
        timeout: DEFAULT_TIMEOUT,
        keep: None,
        shown: 1,
        allow: AllowList::default(),
        options: RunOptions::default(),
    };
    let report = check(&dir.join("font.ttf"), "font.ttf", &s, || Err(OursError::Failed("x".into())));
    assert_eq!(report.outcome, Outcome::BothFailed);
    assert!(report.messages.iter().any(|m| m.contains("not a source")), "{:?}", report.messages);
    assert!(!Oracle::Fontc.builds(Flavour::Cff));
    assert!(Oracle::Fontmake.builds(Flavour::Cff));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn outlines_with_different_points_but_the_same_coverage_are_coverage_equal() {
    use glyphcraft_model::{Node, NodeKind};
    let mut ours = sample();
    ours.glyph_mut("A").unwrap().layers[0].shapes =
        vec![Shape::Path(Contour::rect(0.0, 0.0, 400.0, 400.0)), Shape::Path(Contour::rect(200.0, 200.0, 600.0, 600.0))];
    // The same union drawn by hand, with one more point on its bottom edge.
    let corners =
        [(0.0, 0.0), (200.0, 0.0), (400.0, 0.0), (400.0, 200.0), (600.0, 200.0), (600.0, 600.0), (200.0, 600.0), (200.0, 400.0), (0.0, 400.0)];
    let theirs_font = |dx: f64| {
        let mut f = sample();
        let nodes = corners.iter().map(|&(x, y)| Node::new(x + dx, y, NodeKind::Line)).collect();
        f.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(Contour::new(true, nodes))];
        compile_ttf(&f, &Options { remove_overlap: false, ..Default::default() }).unwrap().bytes
    };
    let ours = compile_ttf(&ours, &Options::default()).unwrap().bytes;

    let exact = compare::compare(&ours, &theirs_font(0.0)).unwrap();
    assert_eq!(table(&exact, "glyf").status, Status::Different);
    let c = compare::compare_with(&ours, &theirs_font(0.0), compare::Outlines::Coverage).unwrap();
    let glyf = table(&c, "glyf");
    assert_eq!(glyf.status, Status::CoverageEqual, "{glyf:?}");
    assert_eq!(glyf.glyphs.map(|g| (g.coverage_equal, g.different)), Some((1, 0)));
    assert_eq!(summarise(&[]).glyphs.len(), 0);

    // Two units to the side is a different shape.
    let c = compare::compare_with(&ours, &theirs_font(2.0), compare::Outlines::Coverage).unwrap();
    let glyf = table(&c, "glyf");
    assert_eq!(glyf.status, Status::Different);
    assert!(glyf.differences.iter().any(|d| d.key == "glyf A outline" && d.ours.contains("coverage differs")), "{glyf:?}");
}

#[test]
fn variable_locations_are_masters_instances_and_midpoints_and_each_is_compared() {
    use crate::variable::{Axis, Space, compare_variable};
    let axis = |tag: &str, minimum, default, maximum| Axis { tag: tag.into(), minimum, default, maximum };
    let space = Space {
        axes: vec![axis("wght", 100.0, 400.0, 900.0), axis("wdth", 75.0, 100.0, 125.0)],
        masters: vec![
            ("Regular".into(), vec![400.0, 100.0]),
            ("Thin".into(), vec![100.0, 100.0]),
            ("Black".into(), vec![900.0, 100.0]),
            ("Condensed".into(), vec![400.0, 75.0]),
        ],
        virtual_masters: vec![("Wide".into(), vec![400.0, 125.0])],
        // A repeat of a master is evaluated once; one outside the axes is left out.
        instances: vec![("Bold".into(), vec![700.0, 100.0]), ("Book".into(), vec![400.0, 100.0]), ("Heavy".into(), vec![1000.0, 100.0])],
        // The second is where the midpoint is, which already covers it.
        intermediate: vec![vec![600.0, 100.0], vec![650.0, 100.0]],
    };
    let (places, dropped) = space.locations();
    let labels: Vec<String> = places.iter().map(|p| p.label()).collect();
    assert_eq!(
        labels,
        [
            "master Regular (wght=400,wdth=100)",
            "master Thin (wght=100,wdth=100)",
            "master Black (wght=900,wdth=100)",
            "master Condensed (wght=400,wdth=75)",
            "virtual master Wide (wght=400,wdth=125)",
            "instance Bold (wght=700,wdth=100)",
            "midpoint (wght=250,wdth=100)",
            "midpoint (wght=650,wdth=100)",
            "midpoint (wght=400,wdth=87.5)",
            "midpoint (wght=400,wdth=112.5)",
            "intermediate layer (wght=600,wdth=100)",
        ]
    );
    assert_eq!(dropped, 1);

    let kerned = |value: f64| {
        let mut f = sample();
        let master = f.masters[0].id.clone();
        std::sync::Arc::make_mut(&mut f.kerning).ltr.set(&master, "A", "B", value);
        f
    };
    let same = compare_variable(&build(&kerned(-40.0), 0), &build(&kerned(-40.0), 0), Some(&space)).unwrap();
    assert_eq!(same.locations, 11);
    for t in &same.tables {
        assert!(matches!(t.status, Status::Identical | Status::Skipped), "{t:?}");
    }
    assert_eq!(same.tables.iter().find(|t| t.tag == "fvar").map(|t| t.status), Some(Status::Skipped));

    let mut taller = kerned(-50.0);
    taller.glyph_mut("B").unwrap().layers[0].shapes = vec![Shape::Path(Contour::rect(80.0, 0.0, 500.0, 720.0))];
    let c = compare_variable(&build(&taller, 0), &build(&kerned(-40.0), 0), Some(&space)).unwrap();
    let check = |tag: &str| c.tables.iter().find(|t| t.tag == tag).unwrap();
    assert_eq!(check("outlines").count, 11, "one difference per location");
    assert_eq!(check("outlines").differences[0].key, "B outline at master Regular (wght=400,wdth=100)");
    let kerning = check("GPOS kerning");
    assert_eq!(kerning.count, 10, "not at the intermediate layer's location");
    assert_eq!(
        kerning.differences[0],
        Difference { key: "A B kerning at master Regular (wght=400,wdth=100)".into(), ours: "-50".into(), theirs: "-40".into() }
    );
    assert_eq!(check("advances").status, Status::Identical);
}

/// Light (wght 100, the origin) and Bold (900): `A V` −40 and −100; `V A` only in Light; `T o`
/// an exception in Light only, over a `T @o` group pair in both; `top` anchors on `A` and
/// `acutecomb` that move between the masters.
pub(crate) fn variable_layout_font() -> Font {
    use std::sync::Arc;

    use glyphcraft_model::{Anchor, Axis, Glyph, GlyphTable, KernFirst, KernTable, Kerning, Layer, Master, MasterKerning};
    let mut f = Font::new("Var Layout");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "light".into(), name: "Light".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
        Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    let layer = |master: &str, width: f64, anchors: Vec<Anchor>| {
        let mut l = Layer::new(master, width);
        l.id = master.into();
        l.shapes = vec![Shape::Path(Contour::rect(0.0, 0.0, width / 2.0, 600.0))];
        l.anchors = anchors;
        l
    };
    let glyph = |name: &str, cp: u32, light: Vec<Anchor>, bold: Vec<Anchor>| {
        let mut g = Glyph::new(name);
        g.unicodes = vec![cp];
        g.layers = vec![layer("light", 400.0, light), layer("bold", 600.0, bold)];
        g
    };
    let mut o = glyph("o", 0x6F, vec![], vec![]);
    o.kern_groups.left = Some("o".into());
    let glyphs = vec![
        glyph("A", 0x41, vec![Anchor::new("top", 200.0, 600.0)], vec![Anchor::new("top", 300.0, 700.0)]),
        glyph("T", 0x54, vec![], vec![]),
        glyph("V", 0x56, vec![], vec![]),
        o,
        glyph("acutecomb", 0x301, vec![Anchor::new("_top", 50.0, 500.0)], vec![Anchor::new("_top", 80.0, 500.0)]),
    ];
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    let pairs = |master: &str, list: &[(&str, &str, f64)]| MasterKerning {
        master: master.into(),
        firsts: list.iter().map(|(a, b, v)| KernFirst { first: (*a).into(), seconds: vec![((*b).into(), *v)] }).collect(),
    };
    f.kerning = Arc::new(Kerning {
        ltr: KernTable(vec![
            pairs("light", &[("A", "V", -40.0), ("V", "A", -20.0), ("T", "@MMK_R_o", -60.0), ("T", "o", -80.0)]),
            pairs("bold", &[("A", "V", -100.0), ("T", "@MMK_R_o", -120.0)]),
        ]),
        ..Kerning::default()
    });
    f
}

#[test]
fn variable_kerning_and_marks_vary_between_masters() {
    use skrifa::raw::types::F2Dot14;
    let font = variable_layout_font();
    let v =
        glyphcraft_compile::var::compile_variable(&font, None, &Options::default(), &glyphcraft_compile::var::VariableOptions::default()).unwrap();
    let f = skrifa::FontRef::new(&v.compiled.bytes).unwrap();
    let names: evaluate::Names = v.compiled.glyph_order.iter().enumerate().map(|(i, n)| (i as u32, n.clone())).collect();
    let kern_at = |t: f32| {
        let (k, _) = evaluate::kerning(&f, &[F2Dot14::from_f32(t)], &names);
        let x = |pair: &str| k.get(pair).map_or(0.0, |v| v[2]);
        [x("A V"), x("V A"), x("T o")]
    };
    // A pair a master lacks is 0 there; an exception a master lacks takes its group's value.
    assert_eq!(kern_at(0.0), [-40.0, -20.0, -80.0]);
    assert_eq!(kern_at(1.0), [-100.0, 0.0, -120.0]);
    assert_eq!(kern_at(0.5), [-70.0, -10.0, -100.0]);

    let mark_at = |t: f32| {
        let (m, _) = evaluate::attachments(&f, &[F2Dot14::from_f32(t)], &names);
        *m.get("base A acutecomb").unwrap()
    };
    let (light, bold, mid) = (mark_at(0.0), mark_at(1.0), mark_at(0.5));
    assert_ne!(light, bold);
    assert_eq!(mid, [(light[0] + bold[0]) / 2.0, (light[1] + bold[1]) / 2.0]);
}

#[test]
fn a_master_without_kerning_takes_the_interpolated_value() {
    use std::sync::Arc;

    use skrifa::raw::types::F2Dot14;
    let mut font = variable_layout_font();
    let mut masters = (*font.masters).clone();
    masters.push(glyphcraft_model::Master {
        id: "mid".into(),
        name: "Medium".into(),
        location: PerAxis::as_read(vec![500.0]),
        ..glyphcraft_model::Master::default()
    });
    font.masters = Arc::new(masters);
    let glyphs: Vec<Arc<glyphcraft_model::Glyph>> = font
        .glyphs
        .iter()
        .map(|g| {
            let mut g = (**g).clone();
            let mut mid = g.layers.iter().find(|l| l.id == "light").unwrap().clone();
            mid.id = "mid".into();
            mid.master = "mid".into();
            mid.width = 500.0;
            for a in &mut mid.anchors {
                a.x += 25.0;
            }
            g.layers.push(mid);
            Arc::new(g)
        })
        .collect();
    font.glyphs = glyphcraft_model::GlyphTable::from_glyphs(glyphs);
    let v =
        glyphcraft_compile::var::compile_variable(&font, None, &Options::default(), &glyphcraft_compile::var::VariableOptions::default()).unwrap();
    let f = skrifa::FontRef::new(&v.compiled.bytes).unwrap();
    let names: evaluate::Names = v.compiled.glyph_order.iter().enumerate().map(|(i, n)| (i as u32, n.clone())).collect();
    let (k, _) = evaluate::kerning(&f, &[F2Dot14::from_f32(0.5)], &names);
    assert_eq!(k.get("A V").map(|v| v[2]), Some(-70.0));
}

/// The Light/Bold layout font with feature code in the reference's variable syntax: an
/// `#ifdef VARIABLE` condition, variable `pos` values, number tokens (`gap` 10 and 30, `fixed` 5
/// in both masters), and `T` with alternate layers from wght 600, the condition's range.
fn variable_feature_font() -> Font {
    use std::sync::Arc;

    use glyphcraft_model::{AxisRule, Features, Glyph, GlyphTable, Layer, NumberDef, Snippet};
    let mut f = variable_layout_font();
    f.numbers = vec![NumberDef { name: "gap".into(), ..Default::default() }, NumberDef { name: "fixed".into(), ..Default::default() }].into();
    let mut masters = (*f.masters).clone();
    masters[0].number_values = glyphcraft_model::Keyed::as_read(vec![10.0, 5.0]);
    masters[1].number_values = glyphcraft_model::Keyed::as_read(vec![30.0, 5.0]);
    f.masters = Arc::new(masters);
    let glyphs: Vec<Arc<Glyph>> = f
        .glyphs
        .iter()
        .map(|g| {
            let mut g = (**g).clone();
            if g.name == "T" {
                for (master, width) in [("light", 300.0), ("bold", 500.0)] {
                    let mut alt = Layer::new(master, width);
                    alt.id = format!("{master}-alt");
                    alt.shapes = vec![Shape::Path(Contour::rect(0.0, 0.0, width / 3.0, 600.0))];
                    alt.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
                    g.layers.push(alt);
                }
            }
            Arc::new(g)
        })
        .collect();
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    let feature = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), ..Default::default() };
    f.features = Arc::new(Features {
        features: vec![
            feature("calt", "#ifdef VARIABLE\ncondition 600 < wght;\nsub A by V;\n#endif\n#ifndef VARIABLE\nsub A by T;\n#endif"),
            feature("kern", "pos A A -10 (wght:900) -50;\npos o T $gap;\npos o o ${fixed * 2};"),
            feature("ss01", "condition 800 < wght < 700;\nsub o by A;"),
        ],
        ..Features::default()
    });
    f
}

#[test]
fn variable_feature_code_compiles_to_feature_variations_and_deltas() {
    use skrifa::raw::TableProvider;
    use skrifa::raw::types::F2Dot14;
    let font = variable_feature_font();
    let v =
        glyphcraft_compile::var::compile_variable(&font, None, &Options::default(), &glyphcraft_compile::var::VariableOptions::default()).unwrap();
    let f = skrifa::FontRef::new(&v.compiled.bytes).unwrap();
    let names: evaluate::Names = v.compiled.glyph_order.iter().enumerate().map(|(i, n)| (i as u32, n.clone())).collect();
    // A condition that can never match drops its rules with a warning that names the feature.
    assert!(v.compiled.warnings.iter().any(|w| w.contains("can never match") && w.contains("ss01")), "{:?}", v.compiled.warnings);

    // The code's condition and the alternate layers share one range, so one record holds both.
    let gsub = f.gsub().unwrap();
    assert_eq!(gsub.feature_variations().unwrap().unwrap().feature_variation_records().len(), 1);
    // rvrn's lookup and the condition's; the `#ifndef VARIABLE` rule is left out.
    assert_eq!(gsub.lookup_list().unwrap().lookup_count(), 2);
    let subs = |t: f32| evaluate::substitutions(&f, &[F2Dot14::from_f32(t)], &names).into_iter().collect::<Vec<_>>();
    assert!(subs(0.5).is_empty());
    let both = ["calt: A -> V", "rvrn: T -> T.BRACKET.varAlt01"];
    assert_eq!(subs(0.625), both);
    assert_eq!(subs(1.0), both);

    // Variable values, number tokens per master and the generated kerning in one store.
    let kern_at = |t: f32| {
        let (k, _) = evaluate::kerning(&f, &[F2Dot14::from_f32(t)], &names);
        let x = |pair: &str| k.get(pair).map_or(f64::NAN, |v| v[2]);
        [x("A A"), x("o T"), x("o o"), x("A V")]
    };
    assert_eq!(kern_at(0.0), [-10.0, 10.0, 10.0, -40.0]);
    assert_eq!(kern_at(1.0), [-50.0, 30.0, 10.0, -100.0]);
    assert_eq!(kern_at(0.5), [-30.0, 20.0, 10.0, -70.0]);
}

#[test]
fn variable_token_expressions_vary_between_masters_and_table_tokens_read_the_origin() {
    use std::sync::Arc;

    use skrifa::raw::types::F2Dot14;
    let mut font = variable_feature_font();
    let mut features = (*font.features).clone();
    features.prefixes =
        vec![glyphcraft_model::Snippet { name: "Prefix".into(), code: "table hhea { CaretOffset $gap; } hhea;".into(), ..Default::default() }];
    // `gap` is 10 in Light (wght 100) and 30 in Bold (900).
    features.features = vec![glyphcraft_model::Snippet {
        name: "kern".into(),
        code: "pos o T ${100 - gap};\npos o o ${gap / 2};\npos V V ${(gap + 5) * 2};\npos T T $gap;".into(),
        ..Default::default()
    }];
    font.features = Arc::new(features);
    // The table token is expanded at the origin: written as is, the feature compiler refuses it.
    let v =
        glyphcraft_compile::var::compile_variable(&font, None, &Options::default(), &glyphcraft_compile::var::VariableOptions::default()).unwrap();
    let f = skrifa::FontRef::new(&v.compiled.bytes).unwrap();
    let names: evaluate::Names = v.compiled.glyph_order.iter().enumerate().map(|(i, n)| (i as u32, n.clone())).collect();
    let kern_at = |t: f32| {
        let (k, _) = evaluate::kerning(&f, &[F2Dot14::from_f32(t)], &names);
        let x = |pair: &str| k.get(pair).map_or(f64::NAN, |v| v[2]);
        [x("o T"), x("o o"), x("V V"), x("T T")]
    };
    assert_eq!(kern_at(0.0), [90.0, 5.0, 30.0, 10.0]);
    assert_eq!(kern_at(1.0), [70.0, 15.0, 70.0, 30.0]);
    assert_eq!(kern_at(0.5), [80.0, 10.0, 50.0, 20.0]);
}

#[test]
fn an_off_by_one_budget_forgives_whole_glyphs_while_it_lasts() {
    let mut nudged = sample();
    // A's top edge one unit higher: two coordinates off by one.
    nudged.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(Contour::rect(60.0, 0.0, 560.0, 701.0))];
    let (ours, theirs) = (build(&sample(), 0), build(&nudged, 0));
    let with = |budget: f64| {
        let options = compare::CompareOptions { off_by_one_budget: budget, ..compare::CompareOptions::new(compare::Outlines::Exact) };
        compare::compare_opts(&ours, &theirs, &options).unwrap()
    };
    let c = with(0.0);
    assert_eq!(table(&c, "glyf").status, Status::Different);
    // A budget that rounds down to no coordinate forgives nothing.
    let c = with(0.001);
    assert_eq!(table(&c, "glyf").status, Status::Different);
    let c = with(100.0);
    let glyf = table(&c, "glyf");
    assert_eq!(glyf.status, Status::Equivalent, "{glyf:?}");
    assert_eq!(glyf.glyphs.map(|g| g.off_by_one), Some(1));
    assert!(glyf.note.as_deref().is_some_and(|n| n.contains("off by one")), "{:?}", glyf.note);
    // Two units is not off by one, whatever the budget.
    nudged.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(Contour::rect(60.0, 0.0, 560.0, 702.0))];
    let theirs = build(&nudged, 0);
    let options = compare::CompareOptions { off_by_one_budget: 100.0, ..compare::CompareOptions::new(compare::Outlines::Exact) };
    assert_eq!(table(&compare::compare_opts(&ours, &theirs, &options).unwrap(), "glyf").status, Status::Different);
}

/// A stand-in fontc that counts its runs in `runs` and records its arguments in `args`, then
/// copies `font` to the path after `-o`.
#[cfg(unix)]
fn counting_tool(dir: &Path, font: &Path) -> PathBuf {
    let body = format!(
        "echo run >> '{d}/runs'; echo \"$@\" > '{d}/args'; while [ $# -gt 0 ]; do if [ \"$1\" = -o ]; then cp '{f}' \"$2\"; exit 0; fi; shift; done; exit 3",
        d = dir.display(),
        f = font.display()
    );
    fake_tool(dir, &body)
}

#[cfg(unix)]
fn runs(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("runs")).map(|s| s.lines().count()).unwrap_or(0)
}

#[cfg(unix)]
#[test]
fn kept_builds_are_reused_as_rebuild_and_the_cache_say() {
    let dir = temp("rebuild");
    let font = dir.join("font.ttf");
    std::fs::write(&font, build(&sample(), 0)).unwrap();
    let source = dir.join("src/Test.ufo");
    std::fs::create_dir_all(&source).unwrap();
    let mut s = settings(counting_tool(&dir, &font), DEFAULT_TIMEOUT);
    s.keep = Some(dir.join("kept"));
    let ours_calls = std::cell::Cell::new(0);
    let ours = || {
        ours_calls.set(ours_calls.get() + 1);
        Ok(Ours { bytes: build(&sample(), 0), warnings: Vec::new(), hint: Hint::default() })
    };
    let first = check(&source, "Test.ufo", &s, ours);
    assert_eq!(first.outcome, Outcome::Compared, "{first:?}");
    assert_eq!(runs(&dir), 1);
    let hash = first.glyphcraft_sha256.clone().unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("kept/Test.ufo/glyphcraft.sha256")).unwrap().trim(), hash);

    // --rebuild ours: the reference build is reused.
    s.options.rebuild = Rebuild::Ours;
    let r = check(&source, "Test.ufo", &s, ours);
    assert_eq!((r.outcome, runs(&dir), ours_calls.get()), (Outcome::Compared, 1, 2), "{r:?}");
    assert!(r.notes.iter().any(|n| n.contains("reused")), "{:?}", r.notes);
    // --rebuild reference: GlyphCraft's font is reused.
    s.options.rebuild = Rebuild::Reference;
    let r = check(&source, "Test.ufo", &s, ours);
    assert_eq!((r.outcome, runs(&dir), ours_calls.get()), (Outcome::Compared, 2, 2), "{r:?}");

    // A cache reuses the reference while the source files and settings stay the same.
    s.options.rebuild = Rebuild::Both;
    s.options.cached = true;
    check(&source, "Test.ufo", &s, ours);
    assert_eq!(runs(&dir), 2);
    s.options.keep_direction = true;
    check(&source, "Test.ufo", &s, ours);
    assert_eq!(runs(&dir), 3, "other settings build again");
    std::fs::write(source.join("fontinfo.plist"), "changed").unwrap();
    check(&source, "Test.ufo", &s, ours);
    assert_eq!(runs(&dir), 4, "a changed source builds again");
    assert!(std::fs::read_to_string(dir.join("args")).unwrap().contains("--keep-direction"));

    // A failed reference build is reported again from its record.
    let failing = fake_tool(&dir, "echo 'it broke' >&2; exit 2");
    s.tool = failing;
    s.options.cached = false;
    let r = check(&source, "Test.ufo", &s, ours);
    assert_eq!(r.outcome, Outcome::ReferenceFailed);
    s.tool = counting_tool(&dir, &font);
    s.options.rebuild = Rebuild::None;
    let r = check(&source, "Test.ufo", &s, ours);
    assert_eq!(r.outcome, Outcome::ReferenceFailed);
    assert!(r.messages.iter().any(|m| m.contains("it broke") && m.contains("earlier run")), "{:?}", r.messages);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn an_expected_hash_skips_the_comparison() {
    let dir = temp("hash");
    let font = dir.join("font.ttf");
    std::fs::write(&font, build(&sample(), 0)).unwrap();
    let source = dir.join("Test.ufo");
    std::fs::create_dir_all(&source).unwrap();
    let mut s = settings(counting_tool(&dir, &font), DEFAULT_TIMEOUT);
    let ours = || Ok(Ours { bytes: build(&sample(), 0), ..Default::default() });
    s.options.expect_hash = Some("0".repeat(64));
    let r = check(&source, "Test.ufo", &s, ours);
    assert_eq!((r.outcome, runs(&dir)), (Outcome::Compared, 1));
    s.options.expect_hash = r.glyphcraft_sha256.clone();
    let r = check(&source, "Test.ufo", &s, ours);
    assert_eq!((r.outcome, runs(&dir)), (Outcome::Unchanged, 1), "{r:?}");
    assert!(r.tables.is_empty());
    assert!(render(&r).contains("unchanged"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn the_tools_are_given_the_options_glyphcraft_is_given() {
    let dir = temp("flags");
    let font = dir.join("font.ttf");
    std::fs::write(&font, build(&sample(), 0)).unwrap();
    let source = dir.join("Test.ufo");
    std::fs::create_dir_all(&source).unwrap();
    let mut s = settings(counting_tool(&dir, &font), DEFAULT_TIMEOUT);
    s.options.no_production_names = true;
    s.options.keep_direction = true;
    let r = check(&source, "Test.ufo", &s, || Ok(Ours { bytes: build(&sample(), 0), ..Default::default() }));
    assert_eq!(r.outcome, Outcome::Compared);
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert!(args.contains("--keep-direction") && args.contains("--no-production-names"), "{args}");
    assert!(r.reference.unwrap().command.contains("--no-production-names"));
    // fontmake keeps overlaps only when asked; the comparison is then exact.
    s.oracle = Oracle::Fontmake;
    assert!(s.removes_overlaps() && !s.tool_flags().keep_overlaps);
    assert_eq!(s.compare_options().outlines, compare::Outlines::Coverage);
    s.options.remove_overlaps = Some(false);
    assert!(s.tool_flags().keep_overlaps);
    assert_eq!(s.compare_options().outlines, compare::Outlines::Exact);
    assert_eq!(s.tool_flags().fontmake_args(true), vec!["--keep-direction", "--no-production-names", "--keep-overlaps"]);
    assert_eq!(s.tool_flags().fontmake_args(false), vec!["--keep-direction", "--no-production-names"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn gftools_mode_builds_one_source_through_the_builder() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("gftools");
    let font = dir.join("font.ttf");
    std::fs::write(&font, build(&sample(), 0)).unwrap();
    let sources = dir.join("sources");
    std::fs::create_dir_all(sources.join("Test.ufo")).unwrap();
    std::fs::write(sources.join("config.yaml"), "sources:\n  - Test.ufo\nextraFontmakeArgs: --filter x\n").unwrap();
    // Records its arguments and the configuration it was given, and writes one font.
    let gftools = dir.join("fake-gftools");
    let body = format!(
        "#!/bin/sh\necho \"$@\" > '{d}/args'; cp \"$2\" '{d}/config-used'\nwhile [ $# -gt 0 ]; do if [ \"$1\" = --experimental-simple-output ]; then mkdir -p \"$2\"; cp '{f}' \"$2/Test-Regular.ttf\"; fi; shift; done\n",
        d = dir.display(),
        f = font.display()
    );
    std::fs::write(&gftools, body).unwrap();
    std::fs::set_permissions(&gftools, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = settings(dir.join("fontc"), DEFAULT_TIMEOUT);
    s.options.mode = Mode::Gftools;
    s.options.gftools = Some(gftools);
    s.options.no_production_names = true;
    let r = check(&sources.join("Test.ufo"), "Test.ufo", &s, || Ok(Ours { bytes: build(&sample(), 0), ..Default::default() }));
    assert_eq!(r.outcome, Outcome::Compared, "{r:?}");
    assert!(!r.has_differences(), "{:?}", r.tables);
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert!(args.starts_with("builder ") && args.contains("--experimental-single-source Test.ufo"), "{args}");
    assert!(args.contains("--experimental-fontc"), "{args}");
    let used = std::fs::read_to_string(dir.join("config-used")).unwrap();
    assert!(used.contains("extraFontmakeArgs: \"--filter x --no-production-names --keep-overlaps\""), "{used}");
    // The copy with the added options is gone; the original is untouched.
    let left: Vec<String> = std::fs::read_dir(&sources).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left.len(), 2, "{left:?}");
    // Without a configuration beside the source, the reference fails with a message.
    let lone = dir.join("lone/Test.ufo");
    std::fs::create_dir_all(&lone).unwrap();
    let r = check(&lone, "lone", &s, || Ok(Ours { bytes: build(&sample(), 0), ..Default::default() }));
    assert_eq!(r.outcome, Outcome::ReferenceFailed);
    assert!(r.messages.iter().any(|m| m.contains("--config")), "{:?}", r.messages);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn extra_fontmake_arguments_are_added_to_a_configuration() {
    use crate::gftools::with_extra_args;
    assert_eq!(with_extra_args("sources: [a]\n", &["--keep-overlaps"]).unwrap(), "sources: [a]\nextraFontmakeArgs: \"--keep-overlaps\"\n");
    assert_eq!(with_extra_args("a: 1", &["-x"]).unwrap(), "a: 1\nextraFontmakeArgs: \"-x\"\n");
    assert_eq!(with_extra_args("extraFontmakeArgs: '--a --b' # why\nb: 2\n", &["-x"]).unwrap(), "extraFontmakeArgs: \"--a --b -x\"\nb: 2\n");
    assert_eq!(with_extra_args("extraFontmakeArgs: --a # why\n", &["-x"]).unwrap(), "extraFontmakeArgs: \"--a -x\"\n");
    assert!(with_extra_args("extraFontmakeArgs: >\n  --a\n", &["-x"]).is_none());
    // An indented key belongs to something else.
    assert!(with_extra_args("x:\n  extraFontmakeArgs: --a\n", &["-x"]).unwrap().ends_with("extraFontmakeArgs: \"-x\"\n"));
    assert_eq!(crate::gftools::relative(Path::new("/a/b/src/F.glyphs"), Path::new("/a/b/src")), PathBuf::from("F.glyphs"));
    assert_eq!(crate::gftools::relative(Path::new("/a/b/src/F.glyphs"), Path::new("/a/c")), PathBuf::from("../b/src/F.glyphs"));
}

#[test]
fn the_html_report_is_drawn_from_the_json_document_with_its_text_escaped() {
    let dir = temp("report");
    let mut r = report_of("<script>alert(1)</script>.glyphs");
    r.tables = vec![TableResult {
        tag: "hmtx".into(),
        status: Status::Different,
        differences: vec![Difference { key: "hmtx A advance".into(), ours: "600".into(), theirs: "650".into() }],
        count: 1,
        note: None,
        allowed: Vec::new(),
        allowed_entries: Vec::new(),
        glyphs: None,
    }];
    let reports = vec![r];
    let doc = serde_json::json!({ "sources": reports, "summary": summarise(&reports) });
    let written = report::write(&dir, &doc, report::Report::Html).unwrap();
    assert_eq!(written.len(), 2);
    let page = std::fs::read_to_string(dir.join(report::REPORT_HTML)).unwrap();
    assert!(!page.contains("<script>") && page.contains("&lt;script&gt;"), "{page}");
    assert!(page.contains("hmtx A advance") && page.contains("650") && page.contains("1 tables differ"), "{page}");
    // --html-only reads the document back and draws the same page.
    assert_eq!(report::html(&report::read(&dir).unwrap()), page);
    std::fs::write(dir.join(report::REPORT_JSON), "{\"summary\": 1}").unwrap();
    assert!(report::read(&dir).unwrap_err().contains("not a report"));
    let _ = std::fs::remove_dir_all(&dir);
}

fn report_of(label: &str) -> SourceReport {
    SourceReport {
        source: label.into(),
        oracle: Oracle::Fontc,
        flavour: Flavour::TrueType,
        outcome: Outcome::Compared,
        messages: Vec::new(),
        reference: None,
        notes: Vec::new(),
        source_reading: Vec::new(),
        tables: Vec::new(),
        glyphcraft_sha256: None,
    }
}

/// `bytes` with its tables changed by `edit`.
pub(crate) fn with_tables(bytes: &[u8], edit: impl FnOnce(&mut glyphcraft_tables::sfnt::SfntFont)) -> Vec<u8> {
    use glyphcraft_tables::sfnt;
    let mut font = sfnt::read(bytes, 0).unwrap();
    edit(&mut font);
    sfnt::write(&font, &sfnt::WriteOptions::default()).unwrap()
}

fn with_features(features: &[(&str, &str)]) -> Vec<u8> {
    use glyphcraft_model::{Features, Snippet};
    let mut f = sample();
    f.features = std::sync::Arc::new(Features {
        features: features.iter().map(|(name, code)| Snippet { name: (*name).into(), code: (*code).into(), ..Default::default() }).collect(),
        ..Features::default()
    });
    build(&f, 0)
}

#[test]
fn a_table_only_one_font_has_is_a_difference() {
    let plain = build(&sample(), 0);
    for tag in [*b"COLR", *b"kern", *b"MATH", *b"BASE", *b"STAT"] {
        let more = with_tables(&plain, |f| f.insert(tag, vec![0, 0, 0, 0]));
        let name = std::str::from_utf8(&tag).unwrap();
        for (ours, theirs, state) in [(&plain, &more, "absent"), (&more, &plain, "present")] {
            let c = compare::compare(ours, theirs).unwrap();
            let t = table(&c, name);
            assert_eq!((t.status, t.differences[0].ours.as_str()), (Status::Different, state), "{t:?}");
        }
    }
}

#[test]
fn a_layout_table_that_cannot_be_read_is_a_difference() {
    let good = with_features(&[("ss01", "sub A by B;")]);
    let broken = with_tables(&good, |f| {
        let gsub = f.get(*b"GSUB").unwrap().to_vec();
        f.insert(*b"GSUB", gsub[..12].to_vec());
    });
    for (ours, theirs) in [(&good, &broken), (&broken, &good)] {
        let c = compare::compare(ours, theirs).unwrap();
        assert_eq!(table(&c, "GSUB").status, Status::Different, "{:?}", table(&c, "GSUB"));
    }
    assert_eq!(table(&compare::compare(&good, &good).unwrap(), "GSUB").status, Status::Identical);
}

#[test]
fn a_code_point_one_subtable_lacks_is_a_difference() {
    // Two format 6 subtables, for platforms 0/3 and 3/1, each mapping `counts` codes from A on.
    let cmap = |counts: [u16; 2]| {
        let mut out: Vec<u8> = Vec::new();
        let subtable = |n: u16| {
            let mut t: Vec<u16> = vec![6, 10 + 2 * n, 0, 0x41, n];
            t.extend((0..n).map(|k| k + 2));
            t
        };
        let first = subtable(counts[0]);
        for v in [0u16, 2, 0, 3, 0, 20, 3, 1, 0, 20 + 2 * first.len() as u16] {
            out.extend(v.to_be_bytes());
        }
        for v in first.into_iter().chain(subtable(counts[1])) {
            out.extend(v.to_be_bytes());
        }
        out
    };
    let plain = build(&sample(), 0);
    let font = |counts| with_tables(&plain, |f| f.insert(*b"cmap", cmap(counts)));
    let c = compare::compare(&font([2, 1]), &font([2, 2])).unwrap();
    let keys: Vec<&str> = table(&c, "cmap").differences.iter().map(|d| d.key.as_str()).collect();
    assert_eq!(keys, vec!["cmap 3/1 0x0042"]);
    assert_eq!(table(&compare::compare(&font([2, 2]), &font([2, 2])).unwrap(), "cmap").status, Status::Identical);
}

#[test]
fn contours_that_run_the_other_way_are_not_coverage_equal() {
    let mut reversed = sample();
    let mut r = Contour::rect(60.0, 0.0, 560.0, 700.0);
    r.nodes.reverse();
    reversed.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(r)];
    let c = compare::compare_with(&build(&reversed, 0), &build(&sample(), 0), compare::Outlines::Coverage).unwrap();
    let glyf = table(&c, "glyf");
    assert_eq!(glyf.status, Status::Different);
    assert!(glyf.differences[0].ours.contains("the other way"), "{glyf:?}");
}

#[test]
fn the_last_lookup_that_attaches_a_mark_decides_its_place() {
    use glyphcraft_model::{Features, Snippet};
    let snippet = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), ..Default::default() };
    let mut f = sample();
    f.features = std::sync::Arc::new(Features {
        prefixes: vec![snippet("Marks", "markClass B <anchor 0 0> @TOP;")],
        features: vec![snippet(
            "mark",
            "lookup one { pos base A <anchor 100 0> mark @TOP; } one;\nlookup two { pos base A <anchor 200 0> mark @TOP; } two;",
        )],
        ..Features::default()
    });
    let bytes = build(&f, 0);
    let font = skrifa::FontRef::new(&bytes).unwrap();
    let names: evaluate::Names = skrifa::GlyphNames::new(&font).iter().map(|(g, n)| (g.to_u32(), n.to_string())).collect();
    let (marks, cut) = evaluate::attachments(&font, &[], &names);
    assert_eq!((marks.get("base A B"), cut), (Some(&[200.0, 0.0]), false));
}

#[test]
fn a_variable_comparison_says_which_glyphs_it_left_out() {
    let whole = build(&sample(), 0);
    let mut fewer = sample();
    fewer.remove_glyph("z").unwrap();
    let c = variable::compare_variable(&build(&fewer, 0), &whole, None).unwrap();
    assert_eq!(c.source_reading.iter().map(|f| f.kind).collect::<Vec<_>>(), vec![FindingKind::GlyphSet]);
    assert!(c.source_reading[0].message.contains("1 only in the reference's (z)"), "{:?}", c.source_reading);
}

#[test]
fn a_font_that_cannot_be_read_is_its_own_sides_failure() {
    let good = build(&sample(), 0);
    assert_eq!(unread(b"not a font", &good), Outcome::GlyphcraftFailed);
    assert_eq!(unread(&good, b"not a font"), Outcome::ReferenceFailed);
    assert_eq!(unread(b"", b""), Outcome::BothFailed);
}
