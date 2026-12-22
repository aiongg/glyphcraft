//! Cases of AFDKO's tests of its outline, instance and font tools, run on our commands and
//! compared with the files those tests expect (P12.tests.20). No reference tool runs.
//!
//! The cases come from AFDKO `tests/{checkoutlinesufo,makeinstancesufo,otf2ttf,rotatefont,
//! ttfcomponentizer,ttfdecomponentizer,sfntedit,sfntdiff,otc2otf,otf2otc,comparefamily,
//! buildcff2vf,otfautohint}_test.py` (commit 21f20b68, Apache License 2.0, Copyright Adobe), at
//! most three per tool. Their files are read from `corpus/`; without it the test is skipped.
//!
//! What a case compares follows what the reference compares, except where our result is free to
//! differ: tables are compared as their XML dumps after the expected text was imported, merged
//! outlines by the area they cover and their number of contours, interpolated values within the half unit
//! the reference rounds away, and Type 1 results as the CFF fonts they convert to, since we read
//! Type 1 and do not write it. Left out: the inputs we do not read (CID-keyed Type 1), the
//! command lines, and `makeinstancesufo` keeping a feature file that an instance already has.
//!
//! Every difference is listed in one failure, by case. A difference that is a choice of ours has
//! a row in [`ACCEPTED`].
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::io::open;
use glyphcraft_geom::{BezPath, PathEl, Point, Shape as _};
use glyphcraft_model::{Font, Layer, Shape};
use glyphcraft_pathops::coverage_difference;
use glyphcraft_tables::convert::read_postscript;
use glyphcraft_tables::sfnt::tag_str;
use glyphcraft_tables::text::{GlyphDetail, ViewOptions, txdump};
use glyphcraft_tables::ttx::{self, DumpOptions, Element, ImportOptions};
use glyphcraft_tables::{Flavour, SfntFont, Tag, WriteOptions};
use serde_json::{Value, json};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::types::GlyphId;
use skrifa::{FontRef, MetadataProvider};

/// The differences that are meant: the start of the case's name, a part of the message, why. A row that covers
/// nothing fails the test, so that the list stays true.
const ACCEPTED: &[(&str, &str, &str)] = &[
    (
        "ttfcomponentizer names",
        r#"found ["aacute", "uni01CE"]"#,
        "`aa` keeps its contours: the font draws the first `a` in it one unit off `a` in three points, the second too, and a glyph changes only when its components give its points (row `outlines componentize`)",
    ),
    ("ttfcomponentizer names", "glyf/TTGlyph[aa]/", "as above"),
    ("ttfcomponentizer names", "maxp/maxPoints", "as above: the font has the points of `aa`"),
    ("rotatefont glyph table", "the advance width is negative", "it gives `a` an advance of -10, which hmtx cannot hold"),
    (
        "comparefamily code pages",
        "ulUnicodeRange1 bit 0",
        "a Unicode range bit is right when the cmap maps any character of the range, as the OpenType specification has it; the reference wants a share of them",
    ),
    ("otfautohint font.cff", "percent: line 1:", "the release that hinted the file is older: otfautohint 5.0.1 hints it as we do, glyph for glyph"),
    ("otfautohint font.cff", "six: line 12:", "as above"),
    ("otfautohint font.cff", "t: line 3:", "as above"),
    ("otfautohint reports", "top.txt: height 486:", "as above: otfautohint 5.0.1 counts 12 zones here"),
    ("otfautohint reports", "top.txt: height 642:", "as above: otfautohint 5.0.1 has the row, for the top of `t`"),
    (
        "otfautohint fontinfo",
        "no_dominant_h_v",
        "a set without DominantH or DominantV is refused; the reference reads it and stops when it hints a glyph of the set (`spec/inventory/13-postscript-hinting.toml`)",
    ),
];

/// What a case finds; `Err` is a step that failed, which is a finding too.
type Found = Result<Vec<String>, String>;

/// A case: its name, and the check, given AFDKO's `tests` folder and an empty folder of its own.
type Case = (&'static str, fn(&Path, &Path) -> Found);

const CASES: &[Case] = &[
    ("checkoutlinesufo ufo3", overlaps_of_a_ufo),
    ("checkoutlinesufo font.otf", overlaps_of_an_otf),
    ("checkoutlinesufo contour order", contour_order),
    ("makeinstancesufo bend", bent_instances),
    ("makeinstancesufo extrapolation", extrapolated_instances),
    ("makeinstancesufo strict", strict_instances),
    ("otf2ttf kanjicid", cid_to_truetype),
    ("otf2ttf blankcid", names_that_do_not_fit),
    ("otf2ttf mixed collection", members_to_truetype),
    ("rotatefont scale", scaled_type1),
    ("rotatefont quarter turn", turned_type1),
    ("rotatefont glyph table", glyph_table),
    ("ttfcomponentizer names from the source", componentized),
    ("ttfcomponentizer names from a GOADB", componentized_by_goadb),
    ("ttfcomponentizer without a source", componentized_alone),
    ("ttfdecomponentizer font", decomponentized),
    ("ttfdecomponentizer folder", decomponentized_folder),
    ("sfntedit add", table_added),
    ("sfntedit replace", table_replaced),
    ("sfntedit missing table", missing_tables),
    ("sfntdiff two weights", two_weights),
    ("sfntdiff two flavours", two_flavours),
    ("sfntdiff no fonts", no_fonts),
    ("otc2otf LtSmbd", unpacked),
    ("otc2otf names", unpacked_names),
    ("otc2otf damaged", damaged_collection),
    ("otf2otc RgIt", packed),
    ("otf2otc shared glyf", packed_with_shared_glyf),
    ("otf2otc collection as input", packed_from_a_collection),
    ("comparefamily font-family", family_findings),
    ("comparefamily code pages", code_pages),
    ("comparefamily no cmap", family_without_cmap),
    ("buildcff2vf GSUBVar", variable_with_rules),
    ("buildcff2vf STAT infinite range", stat_with_open_ranges),
    ("buildcff2vf STAT axis missing", stat_without_an_axis),
    ("otfautohint font.cff", hinted_again),
    ("otfautohint reports", stem_and_zone_reports),
    ("otfautohint fontinfo", fontinfo_files),
];

#[test]
fn afdko_outline_instance_and_font_tool_cases() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/afdko/tests");
    if !tests.is_dir() {
        eprintln!("corpus/afdko absent: skipped (cargo xtask corpus --fetch)");
        return;
    }
    let mut found: Vec<(&str, String)> = Vec::new();
    for (name, check) in CASES {
        let scratch = std::env::temp_dir().join(format!("glyphcraft-afdko-{}-{}", name.replace([' ', '.'], "-"), std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();
        // A panic counts as a finding, so that it hides no other case.
        let messages = match catch_unwind(AssertUnwindSafe(|| check(&tests, &scratch))) {
            Ok(Ok(messages)) => messages,
            Ok(Err(e)) => vec![e],
            Err(_) => vec!["panicked (message above)".into()],
        };
        found.extend(messages.into_iter().map(|m| (*name, m)));
        let _ = std::fs::remove_dir_all(&scratch);
    }

    let covers = |row: &(&str, &str, &str), case: &str, message: &str| case.starts_with(row.0) && message.contains(row.1);
    let mut lines: Vec<String> =
        found.iter().filter(|(c, m)| !ACCEPTED.iter().any(|row| covers(row, c, m))).map(|(c, m)| format!("{c}: {m}")).collect();
    for row in ACCEPTED.iter().filter(|row| !found.iter().any(|(c, m)| covers(row, c, m))) {
        lines.push(format!("{}: the accepted difference `{}` ({}) no longer shows: take its row out of ACCEPTED", row.0, row.1, row.2));
    }
    let differing: BTreeSet<&str> = found.iter().map(|(c, _)| *c).collect();
    eprintln!("AFDKO: {} cases, {} as expected, {} accepted or listed", CASES.len(), CASES.len() - differing.len(), differing.len());
    assert!(lines.is_empty(), "AFDKO: {} findings in {} cases:\n{}", lines.len(), CASES.len(), lines.join("\n"));
}

// ── Running and reading ────────────────────────────────────────────────────────────────────────

fn run(id: &str, params: Value) -> Result<Value, String> {
    run_in(&mut Session::new(), id, params)
}

fn run_in(s: &mut Session, id: &str, params: Value) -> Result<Value, String> {
    s.execute(id, &params).map_err(|e| format!("{id}: {e}"))
}

pub(crate) fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_font(path: &Path) -> Result<SfntFont, String> {
    glyphcraft_tables::read(&read_bytes(path)?, 0).map_err(|e| format!("{}: {e}", path.display()))
}

/// The root element of a dump the suite expects.
pub(crate) fn read_dump(path: &Path) -> Result<Element, String> {
    ttx::parse(&read_text(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

/// Copies a folder's files and folders into `to`.
fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("copying {}: {e}", from.display());
    std::fs::create_dir_all(to).map_err(failed)?;
    for entry in std::fs::read_dir(from).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_folder(&path, &target)?;
        } else {
            // Not `copy`, which would copy a read-only mode too.
            std::fs::write(&target, read_bytes(&path)?).map_err(failed)?;
        }
    }
    Ok(())
}

/// The strings of a JSON array.
fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

/// A finding when `got` is not `want`.
fn unlike<T: PartialEq + std::fmt::Debug>(what: &str, want: &T, got: &T) -> Option<String> {
    (want != got).then(|| format!("{what}: expected {want:?}, found {got:?}"))
}

/// A finding when a call that must be refused was not, or for another reason than `part`.
fn refused(what: &str, result: Result<Value, String>, part: &str) -> Option<String> {
    match result {
        Ok(_) => Some(format!("{what}: accepted, and the reference refuses it")),
        Err(e) if e.contains(part) => None,
        Err(e) => Some(format!("{what}: the message does not name `{part}`: {e}")),
    }
}

// ── Tables ─────────────────────────────────────────────────────────────────────────────────────

/// `font` with `tables` as the dump `root` gives them, bounds and maxima kept as written; no
/// tables named takes them all.
pub(crate) fn with_expected(font: SfntFont, root: &Element, tables: &[Tag]) -> Result<SfntFont, String> {
    ttx::import_tree(font, root, &ImportOptions { tables: tables.to_vec(), keep_bounds: true })
        .map_err(|e| format!("the expected dump cannot be imported: {e}"))
}

/// One table of `font` as an element tree, without the fields that say when it was written.
pub(crate) fn tree(font: &SfntFont, tag: Tag) -> Result<Element, String> {
    let text = ttx::dump(font, &DumpOptions { tables: vec![tag], strict: true, ..DumpOptions::default() }).map_err(|e| e.to_string())?;
    let root = ttx::parse(&text).map_err(|e| e.to_string())?;
    let mut table = root.child(&ttx::tag_to_xml(tag)).cloned().ok_or("the dump lacks the table")?;
    if &tag == b"head" {
        table.children.retain(|c| !["checkSumAdjustment", "created", "modified"].contains(&c.name.as_str()));
    }
    sort_feature_indices(&mut table);
    Ok(table)
}

/// A language system's features are a set: older versions of ttx list them in the order the
/// compiler found them.
fn sort_feature_indices(e: &mut Element) {
    let is_index = |c: &Element| c.name == "FeatureIndex";
    let number = |c: &Element| c.attribute("value").and_then(|v| v.parse::<u32>().ok());
    let mut values: Vec<u32> = e.children.iter().filter(|c| is_index(c)).filter_map(number).collect();
    values.sort_unstable();
    for (child, value) in e.children.iter_mut().filter(|c| is_index(c)).zip(values) {
        for (_, text) in child.attributes.iter_mut().filter(|(name, _)| name == "value") {
            *text = value.to_string();
        }
    }
    e.children.iter_mut().for_each(sort_feature_indices);
}

fn attributes(e: &Element) -> String {
    e.attributes.iter().map(|(k, v)| format!("{k}={v:?}")).collect::<Vec<_>>().join(" ")
}

/// Where `got` first differs from `want`, as a path of element names.
fn first_difference(want: &Element, got: &Element, above: &str) -> Option<String> {
    let index = want.attribute("index").or(want.attribute("name")).map(|i| format!("[{i}]")).unwrap_or_default();
    let path = format!("{above}{}{index}", want.name);
    if want.name != got.name || want.attributes != got.attributes {
        return Some(format!("{path}: expected {} {}, found {} {}", want.name, attributes(want), got.name, attributes(got)));
    }
    if want.text.split_whitespace().ne(got.text.split_whitespace()) {
        return Some(format!("{path}: expected {:?}, found {:?}", want.text.trim(), got.text.trim()));
    }
    let below = format!("{path}/");
    if let Some(found) = want.children.iter().zip(&got.children).find_map(|(w, g)| first_difference(w, g, &below)) {
        return Some(found);
    }
    let (w, g) = (want.children.len(), got.children.len());
    (w != g).then(|| format!("{path}: expected {w} elements, found {g}"))
}

/// The first difference of each of `tables`, compared as dumps.
fn table_differences(want: &SfntFont, got: &SfntFont, tables: &[Tag]) -> Vec<String> {
    let mut out = Vec::new();
    for &tag in tables {
        let name = tag_str(tag);
        match (want.get(tag).is_some(), got.get(tag).is_some()) {
            (false, false) => {}
            (true, false) => out.push(format!("'{name}' is missing")),
            (false, true) => out.push(format!("'{name}' is not expected")),
            (true, true) => match (tree(want, tag), tree(got, tag)) {
                (Ok(w), Ok(g)) => out.extend(first_difference(&w, &g, "")),
                (Err(e), _) => out.push(format!("'{name}': the expected table cannot be dumped: {e}")),
                (_, Err(e)) => out.push(format!("'{name}' cannot be dumped: {e}")),
            },
        }
    }
    out
}

/// What differs between a whole expected dump and `got`: the glyph order, then every table.
fn whole_differences(root: &Element, got: &SfntFont) -> Found {
    let want = with_expected(SfntFont::new(Flavour::TrueType), root, &[])?;
    let order = |font: &SfntFont| ttx::glyph_order(font).map_err(|e| format!("the glyph order: {e}"));
    let mut out: Vec<String> = unlike("glyph order", &order(&want)?, &order(got)?).into_iter().collect();
    let tables: BTreeSet<Tag> = want.tags().into_iter().chain(got.tags()).collect();
    out.extend(table_differences(&want, got, &tables.into_iter().collect::<Vec<_>>()));
    Ok(out)
}

/// The tables whose bytes differ, `head.checkSumAdjustment` aside.
fn byte_differences(want: &SfntFont, got: &SfntFont) -> Vec<String> {
    let bytes = |font: &SfntFont, tag: Tag| {
        font.get(tag).map(|b| {
            let mut b = b.to_vec();
            if let (b"head", Some(adjustment)) = (&tag, b.get_mut(8..12)) {
                adjustment.fill(0);
            }
            b
        })
    };
    let tables: BTreeSet<Tag> = want.tags().into_iter().chain(got.tags()).collect();
    tables
        .into_iter()
        .filter(|&t| bytes(want, t) != bytes(got, t))
        .map(|t| {
            let size = |font: &SfntFont| font.get(t).map_or("no table".to_string(), |b| format!("{} bytes", b.len()));
            format!("'{}': expected {}, found {} (compared byte by byte)", tag_str(t), size(want), size(got))
        })
        .collect()
}

// ── Outlines ───────────────────────────────────────────────────────────────────────────────────

/// Part of an outline's area by which a merged outline may differ: points where two contours
/// cross are rounded, and each tool rounds its own.
const AREA_SHARE: f64 = 0.003;

/// A glyph as it is drawn.
#[derive(Default)]
pub(crate) struct Drawn {
    pub(crate) advance: f64,
    pub(crate) contours: Vec<BezPath>,
}

impl Drawn {
    fn last(&mut self) -> &mut BezPath {
        if self.contours.is_empty() {
            self.contours.push(BezPath::new());
        }
        self.contours.last_mut().unwrap()
    }
}

fn point(x: f32, y: f32) -> Point {
    Point::new(f64::from(x), f64::from(y))
}

impl OutlinePen for Drawn {
    fn move_to(&mut self, x: f32, y: f32) {
        let mut path = BezPath::new();
        path.move_to(point(x, y));
        self.contours.push(path);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.last().line_to(point(x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.last().quad_to(point(cx, cy), point(x, y));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.last().curve_to(point(ax, ay), point(bx, by), point(x, y));
    }
    fn close(&mut self) {
        self.last().close_path();
    }
}

/// Every glyph of `font` by name, drawn at the user location `at`.
pub(crate) fn drawn(font: &SfntFont, at: &[(&str, f32)]) -> Result<BTreeMap<String, Drawn>, String> {
    let names = ttx::glyph_order(font).map_err(|e| e.to_string())?;
    let bytes = glyphcraft_tables::write(font, &WriteOptions::default()).map_err(|e| e.to_string())?;
    let font = FontRef::new(&bytes).map_err(|e| e.to_string())?;
    let location = font.axes().location(at.iter().copied());
    let (outlines, metrics) = (font.outline_glyphs(), font.glyph_metrics(Size::unscaled(), &location));
    let mut out = BTreeMap::new();
    for (i, name) in names.into_iter().enumerate() {
        let gid = GlyphId::new(u32::try_from(i).unwrap());
        let mut glyph = Drawn { advance: f64::from(metrics.advance_width(gid).unwrap_or(0.0)), contours: Vec::new() };
        if let Some(outline) = outlines.get(gid) {
            outline.draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut glyph).map_err(|e| format!("{name} cannot be drawn: {e}"))?;
        }
        out.insert(name, glyph);
    }
    Ok(out)
}

/// Whether two outlines have as many contours and cover the same area.
fn area_difference(glyph: &str, want: &[BezPath], got: &[BezPath]) -> Option<String> {
    if want.len() != got.len() {
        return Some(format!("{glyph}: expected {} contours, found {}", want.len(), got.len()));
    }
    ink_difference(glyph, want, got)
}

/// Whether two outlines cover the same area.
fn ink_difference(glyph: &str, want: &[BezPath], got: &[BezPath]) -> Option<String> {
    match coverage_difference(want, got) {
        Ok(d) if d.within(1.0, AREA_SHARE) => None,
        Ok(d) => Some(format!("{glyph}: {:.0} of {:.0} square units are covered otherwise", d.total, d.ink)),
        Err(e) => Some(format!("{glyph}: cannot be compared: {e}")),
    }
}

fn points(path: &BezPath) -> Vec<Point> {
    path.elements()
        .iter()
        .flat_map(|el| match *el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => vec![p],
            PathEl::QuadTo(a, p) => vec![a, p],
            PathEl::CurveTo(a, b, p) => vec![a, b, p],
            PathEl::ClosePath => Vec::new(),
        })
        .collect()
}

/// Whether two drawings have the same points, each coordinate and the advance within `near`.
fn point_difference(glyph: &str, want: &Drawn, got: &Drawn, near: f64) -> Option<String> {
    if (want.advance - got.advance).abs() > near {
        return Some(format!("{glyph}: expected the advance {}, found {}", want.advance, got.advance));
    }
    let of = |d: &Drawn| d.contours.iter().map(points).collect::<Vec<_>>();
    let (w, g) = (of(want), of(got));
    let sizes = |c: &[Vec<Point>]| c.iter().map(Vec::len).collect::<Vec<_>>();
    if sizes(&w) != sizes(&g) {
        return Some(format!("{glyph}: expected contours of {:?} points, found {:?}", sizes(&w), sizes(&g)));
    }
    let far = w.iter().flatten().zip(g.iter().flatten()).find(|(a, b)| (a.x - b.x).abs() > near || (a.y - b.y).abs() > near);
    far.map(|(a, b)| format!("{glyph}: expected the point ({}, {}), found ({}, {})", a.x, a.y, b.x, b.y))
}

/// The layer of `glyph` on the font's default master.
fn default_layer<'f>(font: &'f Font, glyph: &str) -> Result<&'f Layer, String> {
    let master = font.default_master().map_err(|e| e.to_string())?;
    font.glyph(glyph).and_then(|g| g.layer(&master.id)).ok_or_else(|| format!("{glyph}: missing"))
}

fn contours(layer: &Layer) -> Result<Vec<BezPath>, String> {
    layer
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) => Some(p.to_bez()),
            _ => None,
        })
        .collect()
}

// ── checkoutlinesufo ───────────────────────────────────────────────────────────────────────────

/// The UFO at `path` after `audit.checkOutlines` repaired it.
fn checked(path: &Path, keep_order: bool) -> Result<Font, String> {
    let mut s = Session::new();
    run_in(&mut s, "file.open", json!({"path": path, "keepGlyphNames": true}))?;
    run_in(&mut s, "audit.checkOutlines", json!({"fix": true, "keepOriginal": "none", "keepContourOrder": keep_order}))?;
    s.font().cloned().map_err(|e| e.to_string())
}

/// `ufo3.ufo` with its overlaps removed on the default layer. The reference decomposes the
/// composites it changes and we do not, so only glyphs drawn without components are compared.
fn overlaps_of_a_ufo(tests: &Path, _: &Path) -> Found {
    let data = tests.join("checkoutlinesufo_data");
    let input = data.join("input/ufo3.ufo");
    let (before, _) = open(&input, None).map_err(|e| e.to_string())?;
    let (want, _) = open(&data.join("expected_output/ufo3-dflt-layer.ufo"), None).map_err(|e| e.to_string())?;
    let got = checked(&input, true)?;
    let mut out = Vec::new();
    let mut merged = 0;
    for name in before.glyphs.as_arcs().iter().map(|g| g.name.as_str()) {
        let original = default_layer(&before, name)?;
        if original.shapes.iter().any(|s| matches!(s, Shape::Component(_))) {
            continue;
        }
        let (want, got) = (default_layer(&want, name)?, default_layer(&got, name)?);
        out.extend(area_difference(name, &contours(want)?, &contours(got)?));
        out.extend(unlike(&format!("{name}: width"), &want.width, &got.width));
        merged += usize::from(contours(original)?.len() != contours(want)?.len());
    }
    if merged == 0 {
        out.push("no glyph of the input has contours to merge: the case tests nothing".into());
    }
    Ok(out)
}

/// `font.otf` with its overlaps removed.
fn overlaps_of_an_otf(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("checkoutlinesufo_data");
    let output = scratch.join("font.otf");
    run("audit.checkOutlines", json!({"target": data.join("input/font.otf"), "fix": true, "output": output}))?;
    let got = read_font(&output)?;
    let want = with_expected(got.clone(), &read_dump(&data.join("expected_output/font.ttx"))?, &[*b"CFF "])?;
    let (want, got) = (drawn(&want, &[])?, drawn(&got, &[])?);
    let mut out: Vec<String> = unlike("glyphs", &want.keys().collect::<Vec<_>>(), &got.keys().collect()).into_iter().collect();
    for (name, w) in &want {
        let Some(g) = got.get(name) else { continue };
        out.extend(area_difference(name, &w.contours, &g.contours));
    }
    Ok(out)
}

/// `cid51107` after overlap removal: with its contour order restored, the contours come in the
/// reference's order with the reference's start points; with the order ignored, the same
/// contours come in any order.
///
/// A stroke touches the edge of the counter around it in one point. The reference makes one
/// contour of the two, which passes that point twice (it warns of it) and loses its place; ours
/// keeps the counter and the stroke. The contours inside that counter are compared by the area
/// the glyph covers alone.
fn contour_order(tests: &Path, _: &Path) -> Found {
    const GLYPH: &str = "cid51107";
    // The place of a contour: its box and start point.
    type Places = Vec<([f64; 4], Point)>;
    let places = |layer: &Layer| -> Result<Places, String> {
        let place = |c: &BezPath| {
            let b = c.bounding_box();
            ([b.x0, b.y0, b.x1, b.y1], points(c).first().copied().unwrap_or_default())
        };
        let in_counter = |(b, _): &([f64; 4], Point)| b[1] >= 455.0 && b[3] <= 597.0;
        Ok(contours(layer)?.iter().map(place).filter(|p| !in_counter(p)).collect())
    };
    let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
    let same_box = |a: &[f64; 4], b: &[f64; 4]| a.iter().zip(b).all(|(a, b)| near(*a, *b));
    let data = tests.join("checkoutlinesufo_data");
    let input = data.join("input/contour-restore.ufo");
    let mut out = Vec::new();
    for (keep, expected) in [(true, "restore_contour_order_warned.ufo"), (false, "contour-restore-ignored.ufo")] {
        let what = if keep { "order restored" } else { "order ignored" };
        let mut s = Session::new();
        // The reference writes the repaired glyph to its layer for processed glyphs.
        run_in(&mut s, "file.open", json!({"path": data.join("expected_output").join(expected), "keepGlyphNames": true, "layer": "processed"}))?;
        let repaired = checked(&input, keep)?;
        let (want, got) = (default_layer(s.font().map_err(|e| e.to_string())?, GLYPH)?, default_layer(&repaired, GLYPH)?);
        out.extend(ink_difference(what, &contours(want)?, &contours(got)?));
        let (want, got) = (places(want)?, places(got)?);
        if want.len() != got.len() {
            out.push(format!("{what}: expected {} contours, found {}", want.len(), got.len()));
        } else if keep {
            let other = want.iter().zip(&got).position(|(w, g)| !(same_box(&w.0, &g.0) && near(w.1.x, g.1.x) && near(w.1.y, g.1.y)));
            out.extend(other.map(|i| format!("{what}: contour {i}: expected the box and start {:?}, found {:?}", want[i], got[i])));
        } else {
            let lost = want.iter().filter(|w| !got.iter().any(|g| same_box(&w.0, &g.0)));
            out.extend(lost.map(|w| format!("{what}: no contour with the box {:?}", w.0)));
        }
    }
    Ok(out)
}

// ── makeinstancesufo ───────────────────────────────────────────────────────────────────────────

/// Every number of a layer that interpolation gives, by what it is.
fn layer_values(glyph: &str, layer: &Layer, out: &mut BTreeMap<String, f64>) {
    out.insert(format!("{glyph}: width"), layer.width);
    for (i, shape) in layer.shapes.iter().enumerate() {
        match shape {
            Shape::Path(path) => {
                for (k, node) in path.nodes.iter().enumerate() {
                    out.insert(format!("{glyph}: contour {i} point {k} x"), node.x);
                    out.insert(format!("{glyph}: contour {i} point {k} y"), node.y);
                }
            }
            Shape::Component(c) => {
                for (k, v) in c.affine().as_coeffs().into_iter().enumerate() {
                    out.insert(format!("{glyph}: component {i} ({}) value {k}", c.glyph), v);
                }
            }
            _ => {}
        }
    }
    for a in &layer.anchors {
        out.insert(format!("{glyph}: anchor {} x", a.name), a.x);
        out.insert(format!("{glyph}: anchor {} y", a.name), a.y);
    }
}

const KERNING: &str = "kerning ";

/// The interpolated numbers of a UFO: its default layer and its kerning.
fn instance_values(ufo: &Path) -> Result<BTreeMap<String, f64>, String> {
    let (font, _) = open(ufo, None).map_err(|e| format!("{}: {e}", ufo.display()))?;
    let mut out = BTreeMap::new();
    for g in font.glyphs.as_arcs() {
        layer_values(&g.name, default_layer(&font, &g.name)?, &mut out);
    }
    for first in font.kerning.ltr.0.iter().flat_map(|m| &m.firsts) {
        for (second, v) in &first.seconds {
            out.insert(format!("{KERNING}{} {second}", first.first), *v);
        }
    }
    Ok(out)
}

/// The instances of `designspace`, built without rounding, against the expected UFOs, which the
/// reference rounds.
fn instance_differences(tests: &Path, scratch: &Path, designspace: &str, strict: bool, expected: &[&str]) -> Found {
    let data = tests.join("makeinstancesufo_data");
    let params = json!({
        "input": data.join("input").join(designspace), "outputDir": scratch, "autohint": false, "round": false, "strict": strict,
    });
    let made = run("font.instantiate", params)?;
    let mut out = Vec::new();
    let files: Vec<String> = made["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| Path::new(r["output"].as_str()?).file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    out.extend(unlike("instances", &expected.iter().map(|e| (*e).to_string()).collect(), &files));
    for name in expected {
        let (want, got) = (instance_values(&data.join("expected_output").join(name))?, instance_values(&scratch.join(name))?);
        let keys: BTreeSet<&String> = want.keys().chain(got.keys()).collect();
        // A pair that is not stored is a pair of zero.
        let value = |of: &BTreeMap<String, f64>, k: &String| of.get(k).copied().or(k.starts_with(KERNING).then_some(0.0));
        // One difference a file is enough to find the rest.
        out.extend(keys.into_iter().find_map(|k| match (value(&want, k), value(&got, k)) {
            (Some(w), Some(g)) if (w - g).abs() <= 0.5001 => None,
            (w, g) => Some(format!("{name}: {k}: expected {w:?}, found {g:?}")),
        }));
    }
    Ok(out)
}

/// Locations inside three axes, one of them without a master away from its default.
fn bent_instances(tests: &Path, scratch: &Path) -> Found {
    instance_differences(tests, scratch, "bend_test.designspace", false, &["bend1.ufo", "bend2.ufo", "bend3.ufo"])
}

/// Locations beyond either end of the axis.
fn extrapolated_instances(tests: &Path, scratch: &Path) -> Found {
    instance_differences(tests, scratch, "extrapolation.designspace", false, &["Dummy-ExtraPlus.ufo", "Dummy-ExtraMinus.ufo"])
}

/// Strict mode on masters with points on top of each other; the instances have the features of
/// the source that copies them.
fn strict_instances(tests: &Path, scratch: &Path) -> Found {
    let expected = ["overlapping-Thin.ufo", "overlapping-Black.ufo"];
    let mut out = instance_differences(tests, scratch, "OverlappingPoints.designspace", true, &expected)?;
    for name in expected {
        let words = |ufo: PathBuf| -> Result<Vec<String>, String> {
            Ok(read_text(&ufo.join("features.fea"))?.split_whitespace().map(str::to_string).collect())
        };
        let want = words(tests.join("makeinstancesufo_data/expected_output").join(name))?;
        out.extend(unlike(&format!("{name}: features"), &want, &words(scratch.join(name))?));
    }
    Ok(out)
}

// ── otf2ttf ────────────────────────────────────────────────────────────────────────────────────

/// A CID-keyed font with vertical metrics, every table compared.
fn cid_to_truetype(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("otf2ttf_data");
    let output = scratch.join("kanjicid.ttf");
    run("font.convert", json!({"input": data.join("input/kanjicid.otf"), "to": "ttf", "output": output}))?;
    whole_differences(&read_dump(&data.join("expected_output/kanjicid.ttx"))?, &read_font(&output)?)
}

/// 65,535 glyph names do not fit in a `post` table: it is written without them, and the result
/// says so.
fn names_that_do_not_fit(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("otf2ttf_data");
    let output = scratch.join("blankcid.ttf");
    let made = run("font.convert", json!({"input": data.join("input/blankcid.otf"), "to": "ttf", "postFormat": 2, "output": output}))?;
    let got = read_font(&output)?;
    let want = with_expected(got.clone(), &read_dump(&data.join("expected_output/blankcid.ttx"))?, &[*b"post"])?;
    let mut out = table_differences(&want, &got, &[*b"post"]);
    if !strings(&made["results"][0]["leftBehind"]).iter().any(|l| l.starts_with("glyph names")) {
        out.push(format!("the result does not say that the glyph names were dropped: {made}"));
    }
    Ok(out)
}

/// A collection of a CFF and a TrueType font: each member becomes, or stays, the TrueType font
/// the reference's collection holds.
fn members_to_truetype(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("otf2ttf_data");
    let collection = read_dump(&data.join("expected_output/ttf_ttf.ttx"))?;
    let members: Vec<&Element> = collection.children.iter().filter(|c| c.name == "ttFont").collect();
    let mut out: Vec<String> = unlike("members of the expected dump", &2, &members.len()).into_iter().collect();
    for (face, want) in members.into_iter().enumerate() {
        let output = scratch.join(format!("{face}.ttf"));
        run("font.convert", json!({"input": data.join("input/otf_ttf.ttc"), "to": "ttf", "face": face, "output": output}))?;
        out.extend(whole_differences(want, &read_font(&output)?)?.into_iter().map(|m| format!("member {face}: {m}")));
    }
    Ok(out)
}

// ── rotatefont ─────────────────────────────────────────────────────────────────────────────────

/// What each glyph of a CFF font draws, by name: its width, stem hints and path, one operator a
/// line.
fn glyph_records(font: &SfntFont) -> Result<BTreeMap<String, Vec<String>>, String> {
    let options = ViewOptions { glyph_detail: GlyphDetail::Long, ..ViewOptions::default() };
    let text = txdump::glyphs(font, &options).map_err(|e| e.to_string())?;
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut current = None;
    for line in text.lines() {
        // `glyph[3] {B,U+0042,` starts a record; the code point is the cmap's, not the outline's.
        if let Some((_, rest)) = line.split_once("] {").filter(|(tag, _)| tag.starts_with("glyph[")) {
            let name = rest.split(',').next().unwrap_or_default().to_string();
            out.insert(name.clone(), Vec::new());
            current = Some(name);
        } else if let Some(name) = &current
            && let Some(record) = out.get_mut(name)
        {
            record.push(line.trim().trim_end_matches('}').to_string());
        }
    }
    Ok(out)
}

/// The first line that differs of each glyph of `want`.
fn record_differences(want: &BTreeMap<String, Vec<String>>, got: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    want.iter()
        .filter_map(|(name, w)| {
            let Some(g) = got.get(name) else { return Some(format!("{name}: missing")) };
            let i = (0..w.len().max(g.len())).find(|&i| w.get(i) != g.get(i))?;
            Some(format!("{name}: line {i}: expected {:?}, found {:?}", w.get(i), g.get(i)))
        })
        .collect()
}

/// The zones and standard stems of a CFF font's Private DICT, as its dump lists them.
fn zones_and_stems(font: &SfntFont) -> Result<Vec<String>, String> {
    let text = txdump::font_dict(font).map_err(|e| e.to_string())?;
    let kept = ["BlueValues", "OtherBlues", "StdHW", "StdVW", "StemSnapH", "StemSnapV"];
    Ok(text.lines().filter(|l| l.split_whitespace().next().is_some_and(|k| kept.contains(&k))).map(str::to_string).collect())
}

/// The Type 1 font at `path` as an OpenType CFF font.
fn type1_as_otf(path: &Path, output: &Path) -> Result<SfntFont, String> {
    run("font.convert", json!({"input": path, "to": "otf", "cff": {"subroutinize": false}, "output": output}))?;
    read_font(output)
}

/// `font.pfa` transformed by `matrix` against the font the reference wrote.
fn matrix_differences(tests: &Path, scratch: &Path, matrix: [f64; 6], expected: &str) -> Found {
    let data = tests.join("rotatefont_data");
    let (input, output) = (scratch.join("input.otf"), scratch.join("output.otf"));
    type1_as_otf(&data.join("input/font.pfa"), &input)?;
    run("font.transform", json!({"font": input, "matrix": matrix, "output": output}))?;
    let got = read_font(&output)?;
    let want = type1_as_otf(&data.join("expected_output").join(expected), &scratch.join("expected.otf"))?;
    let (records, ours) = (glyph_records(&want)?, glyph_records(&got)?);
    let mut out: Vec<String> = unlike("glyphs", &records.keys().collect::<Vec<_>>(), &ours.keys().collect()).into_iter().collect();
    out.extend(record_differences(&records, &ours));
    out.extend(unlike("zones and stems", &zones_and_stems(&want)?, &zones_and_stems(&got)?));
    Ok(out)
}

fn scaled_type1(tests: &Path, scratch: &Path) -> Found {
    matrix_differences(tests, scratch, [2.0, 0.0, 0.0, 0.75, 100.0, 200.0], "matrix1.pfa")
}

/// The stems and zones change places and every width becomes the em.
fn turned_type1(tests: &Path, scratch: &Path) -> Found {
    matrix_differences(tests, scratch, [0.0, -1.0, 1.0, 0.0, 0.0, 1000.0], "matrix2.pfa")
}

/// A table that shifts, widens and renames single glyphs, with a rotation. The reference is
/// asked for 45 degrees and turns by half of what it is asked for (`docs/spec/40-compile.md` › A
/// matrix against rotatefont). Its table leaves `.notdef` out, which ours must list.
fn glyph_table(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("rotatefont_data");
    let (input, output, table) = (scratch.join("input.otf"), scratch.join("output.otf"), data.join("input/rotate.txt"));
    type1_as_otf(&data.join("input/font.pfa"), &input)?;
    let mut out = Vec::new();
    if let Err(e) = run("font.transform", json!({"font": input, "rotate": 22.5, "glyphTable": table, "output": output})) {
        out.push(format!("the file is refused: {e}"));
    }
    let mut entries = vec![json!({"source": ".notdef", "output": ".notdef", "advance": null, "x": 0, "y": 0})];
    let mut without_advance = BTreeSet::new();
    for line in read_text(&table)?.lines().filter(|l| !l.trim().is_empty()) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [source, renamed, advance, x, y] = fields[..] else { return Err(format!("the glyph table has a line of another form: {line}")) };
        let number = |t: &str| t.parse::<f64>().map_err(|e| format!("{line}: {e}"));
        let advance = if advance == "None" {
            None
        } else {
            Some(number(advance)?).filter(|a| *a >= 0.0).or_else(|| {
                without_advance.insert(renamed.to_string());
                None
            })
        };
        entries.push(json!({"source": source, "output": renamed, "advance": advance, "x": number(x)?, "y": number(y)?}));
    }
    run("font.transform", json!({"font": input, "rotate": 22.5, "glyphTable": entries, "output": output}))?;
    let want = type1_as_otf(&data.join("expected_output/rotafile.pfa"), &scratch.join("expected.otf"))?;
    // The glyphs whose advance could not be given are compared without it, their first line.
    let records = |font: &SfntFont| -> Result<BTreeMap<String, Vec<String>>, String> {
        let mut all = glyph_records(font)?;
        all.remove(".notdef");
        for name in &without_advance {
            if let Some(record) = all.get_mut(name).filter(|r| !r.is_empty()) {
                record.remove(0);
            }
        }
        Ok(all)
    };
    let (want, got) = (records(&want)?, records(&read_font(&output)?)?);
    out.extend(unlike("glyphs", &want.keys().collect::<Vec<_>>(), &got.keys().collect()));
    out.extend(record_differences(&want, &got));
    Ok(out)
}

// ── ttfcomponentizer and ttfdecomponentizer ────────────────────────────────────────────────────

const COMPOSITES: [&str; 3] = ["aacute", "uni01CE", "aa"];

/// The glyph data and maxima of the font at `output` against the dump `expected`.
fn glyf_differences(expected: &Path, output: &Path) -> Found {
    let got = read_font(output)?;
    let want = with_expected(got.clone(), &read_dump(expected)?, &[*b"glyf", *b"maxp"])?;
    let (w, g) = (tree(&want, *b"glyf")?, tree(&got, *b"glyf")?);
    let mut out: Vec<String> = unlike("glyphs with data", &w.children.len(), &g.children.len()).into_iter().collect();
    out.extend(w.children.iter().zip(&g.children).filter_map(|(w, g)| first_difference(w, g, "glyf/")));
    out.extend(table_differences(&want, &got, &[*b"maxp"]));
    Ok(out)
}

/// The source beside the font says which glyphs are composites, and its lib their final names.
fn componentized(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("ttfcomponentizer_data");
    let output = scratch.join("out.ttf");
    let made = run("outlines.componentize", json!({"font": data.join("input/ttfcomponentizer.ttf"), "output": output}))?;
    let mut out: Vec<String> = unlike("composites", &COMPOSITES.map(str::to_string).to_vec(), &strings(&made["changed"])).into_iter().collect();
    out.extend(glyf_differences(&data.join("expected_output/ttfcomponentizer.ttx"), &output)?);
    Ok(out)
}

/// The source's lib names nothing, so the names come from the GlyphOrderAndAliasDB beside it,
/// which has a header line, a line of one word and two repeated names.
fn componentized_by_goadb(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("ttfcomponentizer_data");
    copy_folder(&data.join("input"), scratch)?;
    let lib = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict/></plist>\n";
    std::fs::write(scratch.join("ttfcomponentizer.ufo/lib.plist"), lib).map_err(|e| e.to_string())?;
    let output = scratch.join("out.ttf");
    let made = run("outlines.componentize", json!({"font": scratch.join("ttfcomponentizer.ttf"), "output": output}))?;
    let mut out: Vec<String> = unlike("composites", &COMPOSITES.map(str::to_string).to_vec(), &strings(&made["changed"])).into_iter().collect();
    out.extend(unlike("lines left out", &3, &strings(&made["warnings"]).len()));
    out.extend(glyf_differences(&data.join("expected_output/ttfcomponentizer.ttx"), &output)?);
    Ok(out)
}

/// A font without a source beside it, and one that is no font.
fn componentized_alone(tests: &Path, scratch: &Path) -> Found {
    let input = tests.join("ttfcomponentizer_data/input");
    let alone = scratch.join("alone.ttf");
    std::fs::write(&alone, read_bytes(&input.join("ttfcomponentizer.ttf"))?).map_err(|e| e.to_string())?;
    let output = scratch.join("out.ttf");
    let mut out = Vec::new();
    out.extend(refused("no source", run("outlines.componentize", json!({"font": alone, "output": output})), "no .ufo source beside"));
    let empty = input.join("not_a_font.ttf");
    out.extend(refused("an empty file", run("outlines.componentize", json!({"font": empty, "output": output})), "not a TrueType font"));
    if output.exists() {
        out.push("a refused call wrote its output".into());
    }
    Ok(out)
}

fn decomponentized(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("ttfdecomponentizer_data");
    let output = scratch.join("out.ttf");
    run("outlines.decompose", json!({"input": data.join("input/hascomponents.ttf"), "output": output}))?;
    glyf_differences(&data.join("expected_output/nocomponents.ttx"), &output)
}

/// A folder stands for the fonts in it.
fn decomponentized_folder(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("ttfdecomponentizer_data");
    let (fonts, output) = (scratch.join("in"), scratch.join("out"));
    std::fs::create_dir_all(&fonts).map_err(|e| e.to_string())?;
    let bytes = read_bytes(&data.join("input/hascomponents.ttf"))?;
    for name in ["One.ttf", "Two.ttf"] {
        std::fs::write(fonts.join(name), &bytes).map_err(|e| e.to_string())?;
    }
    run("outlines.decompose", json!({"input": fonts, "outputDir": output}))?;
    let mut out = Vec::new();
    for name in ["One.ttf", "Two.ttf"] {
        let found = glyf_differences(&data.join("expected_output/nocomponents.ttx"), &output.join(name))?;
        out.extend(found.into_iter().map(|m| format!("{name}: {m}")));
    }
    Ok(out)
}

// ── sfntedit and sfntdiff ──────────────────────────────────────────────────────────────────────

/// A `GDEF` table added to a font without one.
fn table_added(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("sfntedit_data");
    let output = scratch.join("out.otf");
    let table = json!([{"tag": "GDEF", "file": data.join("input/GDEF_italic.tb")}]);
    let made = run("tables.add", json!({"font": data.join("input/italic.otf"), "tables": table, "output": output}))?;
    let mut out: Vec<String> = unlike("added", &vec!["GDEF".to_string()], &strings(&made["added"])).into_iter().collect();
    out.extend(byte_differences(&read_font(&data.join("expected_output/italic_w_GDEF.otf"))?, &read_font(&output)?));
    Ok(out)
}

/// The `CFF ` table replaced: the whole file is the reference's, byte for byte.
fn table_replaced(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("sfntedit_data");
    let output = scratch.join("out.otf");
    let table = json!([{"tag": "CFF", "file": data.join("input/1_fdict.cff")}]);
    let made = run("tables.add", json!({"font": data.join("input/core.otf"), "tables": table, "output": output}))?;
    let mut out: Vec<String> = unlike("replaced", &vec!["CFF".to_string()], &strings(&made["replaced"])).into_iter().collect();
    let expected = data.join("expected_output/1_fdict.otf");
    out.extend(byte_differences(&read_font(&expected)?, &read_font(&output)?));
    if out.is_empty() && read_bytes(&expected)? != read_bytes(&output)? {
        out.push("the tables are the same and the files are not".into());
    }
    Ok(out)
}

/// A table the font does not have is a warning; the other tables named are deleted or extracted.
fn missing_tables(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("sfntedit_data");
    let light = data.join("input/light.otf");
    let mut out = Vec::new();
    let mut warned = |what: &str, made: &Value| {
        if !strings(&made["warnings"]).iter().any(|w| w.contains("xyz")) {
            out.push(format!("{what}: no warning about the table `xyz`: {made}"));
        }
    };
    let output = scratch.join("out.otf");
    let made = run("tables.delete", json!({"font": light, "tables": ["xyz", "GSUB"], "output": output}))?;
    warned("delete", &made);
    let head = scratch.join("head.tb");
    let made = run("tables.extract", json!({"font": light, "tables": ["xyz", {"tag": "head", "file": head}]}))?;
    warned("extract", &made);
    let mut want = read_font(&light)?;
    want.remove(*b"GSUB");
    out.extend(byte_differences(&want, &read_font(&output)?).into_iter().map(|m| format!("delete: {m}")));
    if read_bytes(&head)? != read_bytes(&data.join("expected_output/head_light.tb"))? {
        out.push("extract: the head table is not the reference's".into());
    }
    Ok(out)
}

/// The tables both fonts have and that differ, against the reference's list. Its `sfnt` line is
/// about the table directory, which we do not compare.
fn diff_differences(tests: &Path, a: &str, b: &str, expected: &str) -> Found {
    let data = tests.join("sfntdiff_data");
    let made = run("font.diff", json!({"a": data.join("input").join(a), "b": data.join("input").join(b), "detail": "tables"}))?;
    let tables = made["tables"].as_object().ok_or("the result has no tables")?;
    let got: BTreeSet<String> = tables
        .values()
        .filter(|t| t["a"] == true && t["b"] == true && t["equal"] == false)
        .filter_map(|t| t["tag"].as_str().map(str::to_string))
        .collect();
    let text = read_text(&data.join("expected_output").join(expected))?;
    let want: BTreeSet<String> =
        text.lines().filter_map(|l| l.strip_prefix('\'')?.strip_suffix("' differs.")).filter(|t| *t != "sfnt").map(str::to_string).collect();
    Ok(unlike("tables that differ", &want, &got).into_iter().collect())
}

fn two_weights(tests: &Path, _: &Path) -> Found {
    diff_differences(tests, "regular.otf", "bold.otf", "dflt.txt")
}

/// An OpenType CFF font and its TrueType twin.
fn two_flavours(tests: &Path, _: &Path) -> Found {
    diff_differences(tests, "SourceSerifPro-It.otf", "SourceSerifPro-It.ttf", "bug626.txt")
}

fn no_fonts(tests: &Path, _: &Path) -> Found {
    let input = tests.join("sfntdiff_data/input");
    let made = run("font.diff", json!({"a": input.join("not_a_font_1.otf"), "b": input.join("not_a_font_2.otf")}));
    Ok(refused("two empty files", made, "not_a_font_1.otf").into_iter().collect())
}

// ── otc2otf and otf2otc ────────────────────────────────────────────────────────────────────────

/// The files a collection was unpacked to, in order.
fn unpack(file: &Path, output: &Path) -> Result<Vec<String>, String> {
    let made = run("collection.unpack", json!({"file": file, "outputDir": output}))?;
    let name = |o: &Value| Some(Path::new(o["path"].as_str()?).file_name()?.to_string_lossy().into_owned());
    Ok(made["outputs"].as_array().into_iter().flatten().filter_map(name).collect())
}

/// Two TrueType members with shared tables; one is compared table by table.
fn unpacked(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("otc2otf_data");
    let files = unpack(&data.join("input/LtSmbd.ttc"), scratch)?;
    let expected = ["SourceSerifPro-SemiboldIt.ttf", "SourceSerifPro-LightIt.ttf"].map(str::to_string).to_vec();
    let mut out: Vec<String> = unlike("files", &expected, &files).into_iter().collect();
    let dump = read_dump(&data.join("expected_output/SourceSerifPro-SemiboldIt.ttx"))?;
    out.extend(whole_differences(&dump, &read_font(&scratch.join("SourceSerifPro-SemiboldIt.ttf"))?)?);
    Ok(out)
}

/// Members without a PostScript name, with a Macintosh one only, and without a `name` table.
fn unpacked_names(tests: &Path, scratch: &Path) -> Found {
    let files = unpack(&tests.join("otc2otf_data/input/no_psname-mac_psname-no_name_tb.ttc"), scratch)?;
    let expected = ["no_psname-mac_psname-no_name_tb-font0.ttf", "mac_psname.ttf", "no_psname-mac_psname-no_name_tb-font2.ttf"];
    Ok(unlike("files", &expected.map(str::to_string).to_vec(), &files).into_iter().collect())
}

/// A collection that counts one font more than it holds.
fn damaged_collection(tests: &Path, scratch: &Path) -> Found {
    let file = tests.join("otc2otf_data/input/invalid_num_fonts.ttc");
    let output = scratch.join("out");
    let mut out = Vec::new();
    out.extend(refused("unpack", run("collection.unpack", json!({"file": file, "outputDir": output})), ""));
    out.extend(refused("list", run("collection.list", json!({"file": file})), ""));
    if output.exists() {
        out.push("a refused call wrote files".into());
    }
    Ok(out)
}

/// A collection of `fonts` against the reference's, byte for byte, and the tables it shares.
fn packed_differences(tests: &Path, scratch: &Path, fonts: &[&str], more: Value, expected: &str, shared: &[&str]) -> Found {
    let data = tests.join("otf2otc_data");
    let output = scratch.join("out.ttc");
    let mut params = json!({"fonts": fonts.iter().map(|f| data.join("input").join(f)).collect::<Vec<_>>(), "output": output});
    params.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
    let made = run("collection.pack", params)?;
    let saved: Vec<String> = made["savedBySharing"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
    let mut out: Vec<String> = unlike("shared tables", &shared.iter().map(|t| (*t).to_string()).collect(), &saved).into_iter().collect();
    let (want, got) = (read_bytes(&data.join("expected_output").join(expected))?, read_bytes(&output)?);
    if want != got {
        let at = want.iter().zip(&got).position(|(a, b)| a != b).unwrap_or(want.len().min(got.len()));
        out.push(format!("the files differ from byte {at} on: expected {} bytes, found {}", want.len(), got.len()));
    }
    Ok(out)
}

fn packed(tests: &Path, scratch: &Path) -> Found {
    packed_differences(tests, scratch, &["SourceSansPro-Regular.otf", "SourceSansPro-It.otf"], json!({}), "RgIt.ttc", &["BASE", "DSIG"])
}

/// Both members use the first one's `glyf` table.
fn packed_with_shared_glyf(tests: &Path, scratch: &Path) -> Found {
    let share = json!({"shareTables": [{"tag": "glyf", "index": 0}]});
    packed_differences(tests, scratch, &["font0.ttf", "font1.ttf"], share, "shared_glyf.ttc", &["glyf"])
}

/// A collection and a font: the members of the first come first. The font has the tables of the
/// second member except `head` and `name`, so all but those are stored once.
fn packed_from_a_collection(tests: &Path, scratch: &Path) -> Found {
    let shared = ["OS/2", "cmap", "glyf", "hhea", "hmtx", "loca", "maxp", "post"];
    packed_differences(tests, scratch, &["font.ttc", "font2.ttf"], json!({}), "ttc_input.ttc", &shared)
}

// ── comparefamily ──────────────────────────────────────────────────────────────────────────────

/// The findings of a report: the file stem of the font each is about, its check, code and glyph.
fn findings(report: &Value) -> Vec<(String, String, String, String)> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let stem = |id: &Value| {
        let fonts = report["target"]["fonts"].as_array().into_iter().flatten();
        let path = fonts.filter(|f| f["id"] == *id).find_map(|f| f["path"].as_str());
        path.and_then(|p| Path::new(p).file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    };
    let rows = report["results"].as_array().into_iter().flatten().filter(|r| r["severity"] != "info");
    rows.map(|r| (stem(&r["location"]["font"]), text(&r["check"]), text(&r["code"]), text(&r["location"]["glyph"]))).collect()
}

/// Accented glyphs as wide as their base (single-face test 23) and the OS/2 version (family
/// test 17), against the reference's report.
fn family_findings(tests: &Path, _: &Path) -> Found {
    let data = tests.join("comparefamily_data");
    let expected = read_text(&data.join("expected_output/font-family.txt"))?;
    let widths: BTreeSet<(String, String)> = expected
        .lines()
        .filter_map(|l| l.trim().strip_prefix("Warning: Width of glyph "))
        .filter_map(|l| Some((l.rsplit_once("for font ")?.1.trim_end_matches('.').to_string(), l.split_once(": ")?.0.to_string())))
        .collect();
    let versions: BTreeSet<String> = expected
        .lines()
        .filter_map(|l| l.trim().strip_prefix("Warning: The font "))
        .filter_map(|l| Some(l.split_once(" should have an OS/2 table version")?.0.to_string()))
        .collect();
    if widths.is_empty() || versions.is_empty() {
        return Err("the expected report has no such findings: the case tests nothing".into());
    }
    let report = run("audit.compareFamily", json!({"directory": data.join("input/font-family"), "singleTests": [23], "familyTests": [17]}))?;
    let found = findings(&report);
    let of = |check: &str| found.iter().filter(|f| f.1 == check).cloned().collect::<Vec<_>>();
    let got_widths: BTreeSet<(String, String)> = of("check.metrics.accentedWidths").into_iter().map(|f| (f.0, f.3)).collect();
    let got_versions: BTreeSet<String> = of("check.tables.os2Version").into_iter().map(|f| f.0).collect();
    Ok(unlike("widths", &widths, &got_widths).into_iter().chain(unlike("OS/2 versions", &versions, &got_versions)).collect())
}

/// Six letters do not make a font cover Latin 1 (single-face test 28).
fn code_pages(tests: &Path, _: &Path) -> Found {
    const CHECK: &str = "check.tables.codePageRanges";
    let data = tests.join("comparefamily_data");
    let expected = read_text(&data.join("expected_output/st28_basic_cmap.txt"))?;
    let report = run(
        "audit.run",
        json!({"target": data.join("input/basic_cmap/font.otf"), "profile": "strict", "checks": [CHECK], "config": {CHECK: {"strict": 1}}}),
    )?;
    let bits = |code: &str| -> BTreeSet<u64> {
        let rows = report["results"].as_array().into_iter().flatten().filter(|r| r["code"] == code);
        rows.filter_map(|r| r["data"]["bit"].as_f64()).map(|b| b as u64).collect()
    };
    let mut out = Vec::new();
    for (field, code) in [("ulCodePageRange1", "bad-code-page-bit"), ("ulUnicodeRange1", "bad-range-bit")] {
        let (want, got): (BTreeSet<u64>, _) = (
            expected.lines().filter_map(|l| l.split_once(&format!("{field} bit "))?.1.split_whitespace().next()?.parse().ok()).collect(),
            bits(code),
        );
        out.extend(want.difference(&got).map(|b| format!("{field} bit {b} is not reported")));
        out.extend(got.difference(&want).map(|b| format!("{field} bit {b} is reported, and not by the reference")));
    }
    Ok(out)
}

/// The reference stops on a font without a `cmap`; ours reports it (single-face test 19).
fn family_without_cmap(tests: &Path, _: &Path) -> Found {
    let directory = tests.join("comparefamily_data/input/no_cmap");
    let report = run("audit.compareFamily", json!({"directory": directory, "singleTests": [19], "familyTests": []}))?;
    let found: Vec<(String, String)> = findings(&report).into_iter().map(|f| (f.1, f.2)).collect();
    let want = vec![("check.glyphset.unicodeCmapMissing".to_string(), "no-cmap".to_string())];
    Ok(unlike("findings", &want, &found).into_iter().collect())
}

// ── buildcff2vf ────────────────────────────────────────────────────────────────────────────────

/// The variable font of a designspace of the suite and the compiled masters beside its UFO names.
fn merged(designspace: &Path, output: &Path) -> Result<SfntFont, String> {
    let params = json!({"input": designspace, "masterFinder": "{dirname}/{stem}.otf", "timestamp": "keep", "output": output});
    run("font.mergeMasters", params)?;
    read_font(output)
}

/// A rule that holds over part of the axis becomes an `rvrn` variation beside the masters' own
/// feature. `CFF2` is compared by what it draws, as its encoding is free.
fn variable_with_rules(tests: &Path, scratch: &Path) -> Found {
    let data = tests.join("buildcff2vf_data");
    let got = merged(&data.join("input/GSUBVar/GSUBVar.designspace"), &scratch.join("out.otf"))?;
    // The dump was made from a font without glyph names.
    let text = read_text(&data.join("expected_output/GSUBVar.ttx"))?.replace("glyph00003", "dollar.a");
    let root = ttx::parse(&text).map_err(|e| e.to_string())?;
    let want = with_expected(got.clone(), &root, &[*b"CFF2", *b"GSUB", *b"avar", *b"fvar"])?;
    let mut out = table_differences(&want, &got, &[*b"GSUB", *b"avar", *b"fvar"]);
    for wght in [200.0, 250.0, 400.0, 600.0, 750.0, 900.0] {
        let at = [("wght", wght)];
        let (want, got) = (drawn(&want, &at)?, drawn(&got, &at)?);
        // The deltas of the two tables may round halves another way.
        let first = want.iter().find_map(|(name, w)| point_difference(name, w, got.get(name)?, 1.0));
        out.extend(first.map(|m| format!("at {wght}: {m}")));
    }
    Ok(out)
}

/// A designspace of the `STAT` tests merged and given the `STAT` table of its `override` file.
fn with_stat(tests: &Path, scratch: &Path, name: &str) -> Result<PathBuf, String> {
    let folder = tests.join("buildcff2vf_data/input/STAT_tests").join(name);
    let (made, output) = (scratch.join("merged.otf"), scratch.join("out.otf"));
    merged(&folder.join(format!("{name}.designspace")), &made)?;
    run("tables.importTtx", json!({"font": made, "dumps": [folder.join("override.STAT.ttx")], "output": output}))?;
    Ok(output)
}

/// The codes of the check that every `fvar` axis has a `STAT` record.
fn axis_record_codes(font: &Path) -> Result<Vec<String>, String> {
    let report = run("audit.run", json!({"target": font, "profile": "strict", "checks": ["check.variations.statAxisRecords"]}))?;
    Ok(findings(&report).into_iter().map(|f| f.2).collect())
}

/// Ranges without an end keep the values that stand for infinity.
fn stat_with_open_ranges(tests: &Path, scratch: &Path) -> Found {
    // The reference gives the names it adds ids of its own.
    fn without_name_ids(e: &mut Element) {
        e.children.retain(|c| !["AxisNameID", "ValueNameID", "ElidedFallbackNameID"].contains(&c.name.as_str()));
        e.children.iter_mut().for_each(without_name_ids);
    }
    let output = with_stat(tests, scratch, "STAT_infinite_range")?;
    let got = read_font(&output)?;
    let dump = read_dump(&tests.join("buildcff2vf_data/expected_output/STAT_infinite_range.ttx"))?;
    let want = with_expected(got.clone(), &dump, &[*b"STAT"])?;
    let (mut want, mut got) = (tree(&want, *b"STAT")?, tree(&got, *b"STAT")?);
    without_name_ids(&mut want);
    without_name_ids(&mut got);
    let mut out: Vec<String> = first_difference(&want, &got, "").into_iter().collect();
    out.extend(unlike("findings", &Vec::new(), &axis_record_codes(&output)?));
    Ok(out)
}

/// `STAT` has no record for the `opsz` axis: the reference refuses to build the font, and we
/// report it.
fn stat_without_an_axis(tests: &Path, scratch: &Path) -> Found {
    let output = with_stat(tests, scratch, "STAT_axis_missing")?;
    Ok(unlike("findings", &vec!["missing-axis-records".to_string()], &axis_record_codes(&output)?).into_iter().collect())
}

// ── otfautohint ────────────────────────────────────────────────────────────────────────────────

/// The file holds the hints of an older release of the reference, which hinting it again gives back
/// but for three glyphs.
fn hinted_again(tests: &Path, scratch: &Path) -> Found {
    let input = tests.join("otfautohint_data/input/dummy/font.cff");
    let output = scratch.join("font.cff");
    run("autohint.ps.runFont", json!({"font": input, "output": output}))?;
    let records = |path: &Path| glyph_records(&read_postscript(&read_bytes(path)?).map_err(|e| e.to_string())?.font);
    let (want, got) = (records(&input)?, records(&output)?);
    if !want.values().flatten().any(|l| l.ends_with("stem")) {
        return Err("the input has no stem hints: the case tests nothing".into());
    }
    Ok(record_differences(&want, &got))
}

/// The rows of a stem or zone report: the width or height, how often it occurs, and the glyphs.
type Rows = BTreeMap<i64, (u64, BTreeSet<String>)>;

/// The rows of one of the reference's report files, under its two header lines.
fn expected_rows(path: &Path) -> Result<Rows, String> {
    let mut out = Rows::new();
    for line in read_text(path)?.lines().skip(2).filter(|l| !l.trim().is_empty()) {
        let bad = || format!("{}: a line of another form: {line}", path.display());
        let (numbers, glyphs) = line.split_once('[').ok_or_else(bad)?;
        let mut numbers = numbers.split_whitespace();
        let count = numbers.next().and_then(|n| n.parse().ok()).ok_or_else(bad)?;
        let value = numbers.next().and_then(|n| n.parse().ok()).ok_or_else(bad)?;
        out.insert(value, (count, glyphs.trim_end().trim_end_matches(']').split_whitespace().map(str::to_string).collect()));
    }
    Ok(out)
}

fn report_rows(rows: &Value, key: &str) -> Rows {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r[key].as_f64()?.round() as i64, (r["count"].as_u64()?, strings(&r["glyphs"]).into_iter().collect()))))
        .collect()
}

/// The stem widths, without and with those of curves, and the zones of `font.otf`.
fn stem_and_zone_reports(tests: &Path, _: &Path) -> Found {
    let data = tests.join("otfautohint_data");
    let mut s = Session::new();
    run_in(&mut s, "file.open", json!({"path": data.join("input/dummy/font.otf"), "keepGlyphNames": true}))?;
    let straight = run_in(&mut s, "autohint.ps.reportStems", json!({}))?;
    let all = run_in(&mut s, "autohint.ps.reportStems", json!({"includeCurved": true}))?;
    let zones = run_in(&mut s, "autohint.ps.reportZones", json!({}))?;
    let reports = [
        ("hstm.txt", &straight["horizontal"], "width"),
        ("vstm.txt", &straight["vertical"], "width"),
        ("all.hstm.txt", &all["horizontal"], "width"),
        ("all.vstm.txt", &all["vertical"], "width"),
        ("top.txt", &zones["top"], "height"),
        ("bot.txt", &zones["bottom"], "height"),
    ];
    let mut out = Vec::new();
    for (file, rows, key) in reports {
        let want = expected_rows(&data.join("expected_output/dummy").join(format!("font.otf.{file}")))?;
        let got = report_rows(rows, key);
        let values: BTreeSet<&i64> = want.keys().chain(got.keys()).collect();
        let other = values.into_iter().filter(|v| want.get(v) != got.get(v));
        out.extend(other.map(|v| format!("{file}: {key} {v}: expected {:?}, found {:?}", want.get(v), got.get(v))));
    }
    Ok(out)
}

/// The override files the reference refuses are refused, and the others are taken.
fn fontinfo_files(tests: &Path, _: &Path) -> Found {
    let input = tests.join("otfautohint_data/input");
    let folder = input.join("fontinfo");
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut out = Vec::new();
    for name in &names {
        let text = read_text(&folder.join(name))?;
        let made = run("autohint.ps.runFont", json!({"font": input.join("dummy/font.otf"), "glyphs": ["A"], "fontinfo": text, "dryRun": true}));
        if name.starts_with("bad_") {
            out.extend(refused(name, made, "fontinfo"));
        } else {
            out.extend(made.err().map(|e| format!("{name}: {e}")));
        }
    }
    let bad = names.iter().filter(|n| n.starts_with("bad_")).count();
    out.extend(unlike("files that are refused and taken", &(5, 4), &(bad, names.len() - bad)));
    Ok(out)
}
