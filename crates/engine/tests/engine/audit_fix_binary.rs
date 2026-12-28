//! Audit fixes on compiled fonts (M12.61): `audit.fix` with a file target and the `tables.*`
//! repair commands. Each fault is put into a font exported in code; the check reports it before
//! the fix and not after.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_tables::patch::{PatchOptions, PatchValue, patch_table, set_glyph_bounds};
use glyphcraft_tables::{SfntFont, TableOrder, WriteOptions};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-audit-fix-binary-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A font with two glyphs exported to `dir/Font.ttf`.
fn exported(dir: &Path) -> (Session, PathBuf) {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(80.0, 0.0, 500.0, 700.0)}));
    let ttf = dir.join("Font.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    (s, ttf)
}

fn read(path: &Path) -> SfntFont {
    glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).unwrap()
}

fn save(path: &Path, font: &SfntFont) {
    std::fs::write(path, glyphcraft_tables::write(font, &WriteOptions { order: TableOrder::Keep }).unwrap()).unwrap();
}

fn patch(font: &SfntFont, table: &[u8; 4], fields: &[(&str, f64)]) -> SfntFont {
    let fields = fields.iter().map(|(n, v)| ((*n).to_string(), PatchValue::Number(*v))).collect();
    patch_table(font, &PatchOptions { table: *table, fields }).unwrap()
}

/// A `name` table (format 0) of Windows Unicode records, and Macintosh Roman records for the
/// ASCII ones on platform 1.
fn name_table(records: &[(u16, u16, &str)]) -> Vec<u8> {
    let mut sorted: Vec<&(u16, u16, &str)> = records.iter().collect();
    sorted.sort_by_key(|(p, id, _)| (*p, *id));
    let (mut head, mut storage) = (Vec::new(), Vec::new());
    head.extend(0u16.to_be_bytes());
    head.extend((sorted.len() as u16).to_be_bytes());
    head.extend((6 + 12 * sorted.len() as u16).to_be_bytes());
    for (platform, id, text) in sorted {
        let bytes: Vec<u8> = if *platform == 1 { text.bytes().collect() } else { text.encode_utf16().flat_map(u16::to_be_bytes).collect() };
        let (encoding, language) = if *platform == 1 { (0u16, 0u16) } else { (1, 0x409) };
        for v in [*platform, encoding, language, *id, bytes.len() as u16, storage.len() as u16] {
            head.extend(v.to_be_bytes());
        }
        storage.extend(bytes);
    }
    head.extend(storage);
    head
}

/// The results of `checks` on `path` that carry a fix.
fn fixable(s: &mut Session, path: &Path, checks: &[&str]) -> Vec<(String, String)> {
    let r = run(s, "audit.run", json!({"target": path, "profile": "strict", "checks": checks, "maxResults": 10000}));
    pairs(&r)
}

fn pairs(doc: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = doc["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["fix"]["id"].is_string())
        .map(|r| (r["check"].as_str().unwrap().to_string(), r["code"].as_str().unwrap().to_string()))
        .collect();
    out.sort();
    out.dedup();
    out
}

const TABLE_CHECKS: [&str; 10] = [
    "check.metrics.maxAdvanceWidth",
    "check.metrics.caretSlope",
    "check.metrics.fontBBox",
    "check.metrics.xAvgCharWidth",
    "check.metrics.strikeoutAndScripts",
    "check.tables.os2Version",
    "check.tables.dsig",
    "check.outlines.pointsOutsideBBox",
    "check.hinting.smartDropout",
    "check.names.whitespace",
];

#[test]
fn audit_fix_on_a_file_clears_each_table_fault() {
    let dir = scratch("faults");
    let (mut s, ttf) = exported(&dir);
    let mut font = read(&ttf);
    font = patch(&font, b"hhea", &[("advanceWidthMax", 1.0), ("caretSlopeRise", 0.0)]);
    font = patch(&font, b"head", &[("yMax", 5000.0)]);
    font = patch(&font, b"OS/2", &[("xAvgCharWidth", 1.0), ("yStrikeoutSize", 0.0)]);
    let mut os2 = font.get(*b"OS/2").unwrap().to_vec();
    os2[0..2].copy_from_slice(&3u16.to_be_bytes());
    font.insert(*b"OS/2", os2);
    font.insert(*b"DSIG", vec![0, 0, 0, 1, 0, 0, 0, 0]);
    font.remove(*b"prep");
    let bytes = std::fs::read(&ttf).unwrap();
    let a = skrifa::MetadataProvider::charmap(&skrifa::FontRef::new(&bytes).unwrap()).map('A').unwrap().to_u32() as u16;
    font = set_glyph_bounds(&font, &[(a, [100, 100, 200, 200])]).unwrap();
    font.insert(*b"name", name_table(&[(3, 1, "Fix  Me "), (3, 2, "Regular"), (3, 4, "Fix Me Regular"), (3, 6, "FixMe-Regular"), (1, 1, "Fix")]));
    save(&ttf, &font);
    let original = std::fs::read(&ttf).unwrap();

    let before = fixable(&mut s, &ttf, &TABLE_CHECKS);
    for check in TABLE_CHECKS {
        assert!(before.iter().any(|(c, _)| c == check), "{check} reports the fault before the fix: {before:?}");
    }
    let mut checks: Vec<&str> = TABLE_CHECKS.to_vec();
    checks.push("check.names.noMacRecords");
    let r = run(&mut s, "audit.fix", json!({"target": ttf, "profile": "strict", "checks": checks, "safeOnly": false}));
    let output = PathBuf::from(r["output"].as_str().unwrap());
    assert_eq!(output, dir.join("Font.fixed.ttf"));
    assert_eq!(std::fs::read(&ttf).unwrap(), original, "the input is never changed");
    let commands: Vec<&str> = r["applied"].as_array().unwrap().iter().map(|a| a["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["tables.delete", "tables.cleanNameRecords", "tables.recalculate"], "the file-target order");
    assert_eq!(pairs(&r["remaining"]), Vec::<(String, String)>::new(), "every fault is cleared");
    assert_eq!(fixable(&mut s, &output, &checks), Vec::<(String, String)>::new());
    let leftovers: Vec<_> =
        std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with('.')).collect();
    assert!(leftovers.is_empty(), "no temporary file is left behind");
}

#[test]
fn audit_fix_on_a_file_plans_skips_and_writes_all_or_nothing() {
    let dir = scratch("plan");
    let (mut s, ttf) = exported(&dir);
    let font = patch(&read(&ttf), b"hhea", &[("advanceWidthMax", 1.0)]);
    let mut font = font;
    font.insert(*b"DSIG", vec![0, 0, 0, 1, 0, 0, 0, 0]);
    save(&ttf, &font);
    let checks = ["check.metrics.maxAdvanceWidth", "check.tables.dsig", "check.metrics.useTypoMetrics"];

    let dry = run(&mut s, "audit.fix", json!({"target": ttf, "profile": "strict", "checks": checks, "dryRun": true}));
    let planned: Vec<&str> = dry["planned"].as_array().unwrap().iter().map(|c| c["command"].as_str().unwrap()).collect();
    assert_eq!(planned, ["tables.delete", "tables.recalculate"]);
    assert_eq!(dry["planned"][1]["params"]["fields"], json!(["hhea.advanceWidthMax"]));
    assert!(!dir.join("Font.fixed.ttf").exists(), "a dry run writes nothing");

    // useTypoMetrics changes the design: skipped unless safeOnly is false.
    let r = run(&mut s, "audit.fix", json!({"target": ttf, "profile": "strict", "checks": checks, "inPlace": true}));
    assert_eq!(r["output"], json!(ttf));
    let skipped = r["skipped"].as_array().unwrap();
    if let Some(typo) = skipped.iter().find(|k| k["check"] == "check.metrics.useTypoMetrics") {
        assert!(typo["reason"].as_str().unwrap().contains("safeOnly"));
    }
    assert!(fixable(&mut s, &ttf, &checks[..2]).is_empty(), "the input itself is fixed with inPlace");

    // A refused write leaves the existing output alone.
    let font = patch(&read(&ttf), b"hhea", &[("advanceWidthMax", 1.0)]);
    save(&ttf, &font);
    let out = dir.join("Out.ttf");
    std::fs::write(&out, b"keep").unwrap();
    let refused = s.execute("audit.fix", &json!({"target": ttf, "profile": "strict", "checks": checks, "output": out, "noClobber": true}));
    assert!(refused.is_err());
    assert_eq!(std::fs::read(&out).unwrap(), b"keep");
    let leftovers = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with('.')).count();
    assert_eq!(leftovers, 0, "the temporary copy is removed");
    assert!(s.execute("audit.fix", &json!({"target": ttf, "results": ["r1"]})).is_err(), "result ids belong to the open document");
}

#[test]
fn tables_recalculate_recomputes_the_named_fields_only() {
    let dir = scratch("recalc");
    let (mut s, ttf) = exported(&dir);
    let font = patch(&read(&ttf), b"hhea", &[("advanceWidthMax", 1.0), ("caretSlopeRise", 0.0)]);
    let font = patch(&font, b"OS/2", &[("fsType", 8.0)]);
    save(&ttf, &font);
    let r = run(&mut s, "tables.recalculate", json!({"font": ttf, "fields": ["hhea.caretSlopeRun"], "values": {"OS/2.fsType": 0}}));
    let fields: Vec<&str> = r["changed"].as_array().unwrap().iter().map(|c| c["field"].as_str().unwrap()).collect();
    assert_eq!(fields, ["hhea.caretSlopeRise", "OS/2.fsType"], "one field of a group stands for the group; values come last");
    let out = read(Path::new(r["output"].as_str().unwrap()));
    assert_eq!(glyphcraft_tables::patch::read_field(&out, *b"hhea", "advanceWidthMax").unwrap(), PatchValue::Number(1.0), "fields not named stay");
    assert_eq!(glyphcraft_tables::patch::read_field(&out, *b"hhea", "caretSlopeRise").unwrap(), PatchValue::Number(1.0));

    let r = run(&mut s, "tables.recalculate", json!({"font": ttf, "inPlace": true}));
    assert!(r["changed"].as_array().unwrap().iter().any(|c| c["field"] == "hhea.advanceWidthMax"), "the defaults include advanceWidthMax");
    assert!(s.execute("tables.recalculate", &json!({"font": ttf, "fields": ["OS/2.achVendID"]})).is_err(), "not a derived field");
    assert!(s.execute("tables.recalculate", &json!({"font": ttf, "fields": ["OS/2.usWeightClass"]})).is_err(), "a static font has no wght axis");
}

/// The boxes stored in `glyf`, by glyph id.
fn boxes(font: &SfntFont) -> Vec<Option<[i16; 4]>> {
    use skrifa::raw::TableProvider;
    let bytes = glyphcraft_tables::write(font, &WriteOptions { order: TableOrder::Keep }).unwrap();
    let f = skrifa::FontRef::new(&bytes).unwrap();
    let (loca, glyf) = (f.loca(None).unwrap(), f.glyf().unwrap());
    (0..u32::from(f.maxp().unwrap().num_glyphs()))
        .map(|g| loca.get_glyf(skrifa::GlyphId::new(g), &glyf).unwrap().map(|g| [g.x_min(), g.y_min(), g.x_max(), g.y_max()]))
        .collect()
}

/// `glyf.bounds` gives a composite the box of its points in one run, also when the stored xMin of
/// its base, of a base's base or of the composite itself is wrong, or when its side bearing is not
/// its xMin, or that of an empty glyph it takes its metrics from is not 0: drawing it would move it
/// by that difference.
#[test]
fn tables_recalculate_boxes_composites_where_their_points_lie() {
    use glyphcraft_engine::model::{Alignment, Component, ComponentInfo, ComponentInfoBox, Shape};
    let dir = scratch("recalc-composites");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "O", "nodes": rect(200.0, 710.0, 300.0, 800.0)}));
    // C draws A and O, D draws C moved, E draws C where it is, F draws the space, whose advance it has, and O.
    s.edit("composites", |font| {
        let space = font.glyph("space").unwrap().layers[0].width;
        font.glyph_mut("F")?.layers[0].width = space;
        for (glyph, parts) in [
            ("C", vec![("A", 0.0), ("O", 25.0)]),
            ("D", vec![("C", 35.0)]),
            ("E", vec![("C", 0.0), ("O", 400.0)]),
            ("F", vec![("space", 0.0), ("O", 0.0)]),
        ] {
            for (base, x) in parts {
                let mut c = Component::new(base, x, 0.0);
                c.info = ComponentInfoBox::new(ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
                font.glyph_mut(glyph)?.layers[0].shapes.push(Shape::Component(c));
            }
        }
        Ok(())
    })
    .unwrap();
    let ttf = dir.join("Font.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0, "removeOverlap": false}));
    let original = read(&ttf);
    let right = boxes(&original);
    let bytes = std::fs::read(&ttf).unwrap();
    let gid = |c: char| skrifa::MetadataProvider::charmap(&skrifa::FontRef::new(&bytes).unwrap()).map(c).unwrap().to_u32() as u16;
    assert_eq!(right[usize::from(gid('C'))], Some([60, 0, 560, 800]));
    assert_eq!(right[usize::from(gid('D'))], Some([95, 0, 595, 800]));
    assert_eq!(right[usize::from(gid('E'))], Some([60, 0, 700, 800]));
    assert_eq!(right[usize::from(gid('F'))], Some([200, 710, 300, 800]));

    for (wrong, side_bearing) in
        [(vec!['A'], None), (vec!['C'], None), (vec!['A', 'C', 'E'], None), (vec!['D'], Some('D')), (vec!['A'], Some('E')), (vec!['A'], Some(' '))]
    {
        let bad: Vec<(u16, [i16; 4])> = wrong.iter().map(|c| (gid(*c), [-500, 0, 550, 800])).collect();
        let mut font = set_glyph_bounds(&original, &bad).unwrap();
        if let Some(c) = side_bearing {
            // hmtx: one advance and side bearing for each glyph up to hhea.numberOfHMetrics, side bearings after.
            let hhea = original.get(*b"hhea").unwrap();
            let long = usize::from(u16::from_be_bytes([hhea[34], hhea[35]]));
            let g = usize::from(gid(c));
            let at = if g < long { g * 4 + 2 } else { long * 4 + (g - long) * 2 };
            let mut hmtx = original.get(*b"hmtx").unwrap().to_vec();
            hmtx[at..at + 2].copy_from_slice(&7i16.to_be_bytes());
            font.insert(*b"hmtx", hmtx);
        }
        save(&ttf, &font);
        let r = run(&mut s, "tables.recalculate", json!({"font": ttf, "fields": ["glyf.bounds"], "inPlace": true}));
        assert_eq!(boxes(&read(&ttf)), right, "{wrong:?}, side bearing of {side_bearing:?}");
        assert_eq!(r["changed"].as_array().unwrap().len(), wrong.len(), "only the wrong boxes change: {r}");
    }
}

#[test]
fn tables_recalculate_recomputes_maxp_counts_and_vhea_extents() {
    let dir = scratch("recalc-maxp-vhea");
    let (mut s, ttf) = exported(&dir);
    let field = |f: &SfntFont, table: &[u8; 4], name: &str| glyphcraft_tables::patch::read_field(f, *table, name).unwrap();
    let original = read(&ttf);
    let points = field(&original, b"maxp", "maxPoints");
    let contours = field(&original, b"maxp", "maxContours");
    assert!(s.execute("tables.recalculate", &json!({"font": ttf, "fields": ["vhea.extents"]})).is_err(), "the font has no vhea");

    // Wrong maxp maxima, and vertical metrics with every advance 1000 and every top side
    // bearing 100 under a vhea whose derived fields are all 0.
    let mut font = patch(&original, b"maxp", &[("maxPoints", 1.0), ("maxContours", 0.0)]);
    let maxp = font.get(*b"maxp").unwrap();
    let count = u16::from_be_bytes([maxp[4], maxp[5]]);
    let mut vhea = Vec::new();
    for v in [0x0001u16, 0x1000, 880, (-120i16) as u16, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, count] {
        vhea.extend(v.to_be_bytes());
    }
    let vmtx: Vec<u8> = (0..count).flat_map(|_| [1000u16.to_be_bytes(), 100i16.to_be_bytes()].concat()).collect();
    font.insert(*b"vhea", vhea);
    font.insert(*b"vmtx", vmtx);
    save(&ttf, &font);

    let r = run(&mut s, "tables.recalculate", json!({"font": ttf, "fields": ["maxp.maxPoints", "vhea.yMaxExtent"], "inPlace": true}));
    let fields: Vec<&str> = r["changed"].as_array().unwrap().iter().map(|c| c["field"].as_str().unwrap()).collect();
    assert!(fields.contains(&"maxp.maxPoints") && fields.contains(&"maxp.maxContours"), "{r}");
    assert!(fields.contains(&"vhea.advanceHeightMax") && fields.contains(&"vhea.yMaxExtent"), "{r}");
    let out = read(&ttf);
    assert_eq!(field(&out, b"maxp", "maxPoints"), points, "the compiler's value again");
    assert_eq!(field(&out, b"maxp", "maxContours"), contours);
    assert_eq!(field(&out, b"vhea", "advanceHeightMax"), PatchValue::Number(1000.0));
    assert_eq!(field(&out, b"vhea", "minTopSideBearing"), PatchValue::Number(100.0));
    // A and B are 700 units tall: 1000 - 100 - 700 below, 100 + 700 above at least.
    let PatchValue::Number(below) = field(&out, b"vhea", "minBottomSideBearing") else { panic!() };
    let PatchValue::Number(extent) = field(&out, b"vhea", "yMaxExtent") else { panic!() };
    assert!(below <= 200.0 && extent >= 800.0, "{below} {extent}");
    assert_eq!(field(&out, b"vhea", "vertTypoAscender"), PatchValue::Number(880.0), "fields not derived stay");
}

#[test]
fn tables_clean_name_records_and_rebuild_cmap_work_on_files() {
    let dir = scratch("names");
    let (mut s, ttf) = exported(&dir);
    let mut font = read(&ttf);
    font.insert(*b"name", name_table(&[(3, 1, "Fix\nMe"), (3, 3, "  "), (3, 6, "FixMe-Regular"), (1, 1, "Fix")]));
    save(&ttf, &font);
    let r = run(&mut s, "tables.cleanNameRecords", json!({"font": ttf}));
    assert_eq!((r["removed"].as_u64(), r["changed"].as_u64()), (Some(2), Some(1)));
    let out = PathBuf::from(r["output"].as_str().unwrap());
    assert!(fixable(&mut s, &out, &["check.names.lineBreaks", "check.names.emptyRecords", "check.names.noMacRecords"]).is_empty());

    let r = run(&mut s, "tables.rebuildCmap", json!({"font": ttf, "output": dir.join("Cmap.ttf")}));
    assert!(r["mappings"].as_u64().unwrap() >= 2);
    let before = run(&mut s, "audit.run", json!({"target": ttf, "profile": "strict", "checks": ["check.tables.cmapFormat12"]}));
    let after = run(&mut s, "audit.run", json!({"target": dir.join("Cmap.ttf"), "profile": "strict", "checks": ["check.tables.cmapFormat12"]}));
    assert_eq!(pairs(&after), pairs(&before), "a font without code points beyond the BMP keeps passing");
    assert!(s.execute("tables.dropAxis", &json!({"font": ttf, "axis": "wght"})).is_err(), "a static font has no axis to drop");
}

#[test]
fn audit_fix_on_a_file_builds_a_missing_hvar_table() {
    let dir = scratch("hvar");
    let source = dir.join("TestSans.glyphs");
    std::fs::write(&source, crate::export::TWO_MASTERS).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": source}));
    run(&mut s, "file.exportVariable", json!({"destination": dir, "timestamp": 0}));
    let ttf = dir.join("TestSansVF.ttf");
    let mut font = read(&ttf);
    font.remove(*b"HVAR");
    save(&ttf, &font);
    let checks = ["check.variations.hvarMissing"];
    let found = run(&mut s, "audit.run", json!({"target": ttf, "profile": "strict", "checks": checks}));
    let fix = &found["results"][0]["fix"];
    assert_eq!(fix["available"], true, "{fix}");
    assert_eq!(fix["command"], "audit.fix");
    assert_eq!(fix["params"], json!({"target": ttf, "profile": "strict", "checks": checks}));
    assert_eq!(fix["via"], "variations.buildHvar");

    let r = run(&mut s, "audit.fix", json!({"target": ttf, "profile": "strict", "checks": checks}));
    assert_eq!(r["applied"][0]["command"], "variations.buildHvar", "{r}");
    assert_eq!(r["applied"][0]["result"]["hvar"], "built", "{r}");
    let fixed = dir.join("TestSansVF.fixed.ttf");
    assert!(read(&fixed).get(*b"HVAR").is_some());
    assert!(fixable(&mut s, &fixed, &checks).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn audit_fix_in_place_through_a_symlink_writes_the_linked_file_and_keeps_the_link() {
    let dir = scratch("symlink");
    let (mut s, real) = exported(&dir);
    save(&real, &patch(&read(&real), b"hhea", &[("advanceWidthMax", 1.0)]));
    let link = dir.join("Link.ttf");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let checks = ["check.metrics.maxAdvanceWidth"];
    assert!(!fixable(&mut s, &link, &checks).is_empty());

    let r = run(&mut s, "audit.fix", json!({"target": link, "profile": "strict", "checks": checks, "inPlace": true}));
    assert_eq!(r["applied"].as_array().unwrap().len(), 1, "{r}");
    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link stays a link");
    assert!(fixable(&mut s, &real, &checks).is_empty(), "the linked file is fixed");
}

#[test]
fn tables_recalculate_rewrites_the_cff_font_bbox_and_is_fixed_pitch() {
    use glyphcraft_tables::patch::{CFF_FONT_BBOX, CFF_IS_FIXED_PITCH, cff_top_ints, set_cff_top_ints};
    let dir = scratch("recalc-cff-top");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(80.0, -10.0, 500.0, 720.0)}));
    // The right edge of the font: a curve that reaches exactly 649.
    let curved = json!([
        {"x": 0, "y": -188}, {"x": 648, "y": -188}, {"x": 650, "y": -186, "type": "offcurve"}, {"x": 649, "y": -185, "type": "offcurve"},
        {"x": 645, "y": -186, "type": "curve"}, {"x": 645, "y": 0}, {"x": 0, "y": 0},
    ]);
    run(&mut s, "path.addPath", json!({"glyph": "C", "nodes": curved}));
    let otf = dir.join("Font.otf");
    run(&mut s, "file.exportStatic", json!({"outlines": "cff", "destination": otf, "timestamp": 0}));
    // post.isFixedPitch as the advances give it, so that only the CFF entry disagrees.
    run(&mut s, "tables.recalculate", json!({"font": otf, "fields": ["post.isFixedPitch"], "inPlace": true}));
    let original = read(&otf);
    let PatchValue::Number(post_fixed) = glyphcraft_tables::patch::read_field(&original, *b"post", "isFixedPitch").unwrap() else { panic!() };
    let fixed = i64::from(post_fixed != 0.0);
    let compiled_box = cff_top_ints(&original, CFF_FONT_BBOX).unwrap();
    assert_eq!(compiled_box.as_ref().map(|b| b[2]), Some(649));

    let broken = set_cff_top_ints(&original, CFF_FONT_BBOX, &[0, 0, 1, 1]).unwrap();
    let broken = set_cff_top_ints(&broken, CFF_IS_FIXED_PITCH, &[1 - fixed]).unwrap();
    save(&otf, &broken);
    let checks = json!(["check.metrics.fontBBox", "check.metrics.monospaceFlags"]);
    let codes = |doc: &Value| -> Vec<String> {
        let mut list: Vec<String> = doc["results"].as_array().unwrap().iter().map(|r| r["code"].as_str().unwrap().to_string()).collect();
        list.retain(|c| c.starts_with("head-cff") || c.starts_with("cff-"));
        list.sort();
        list
    };
    let before = run(&mut s, "audit.run", json!({"target": otf, "profile": "strict", "checks": checks}));
    assert_eq!(codes(&before), ["cff-is-fixed-pitch", "head-cff-differ"], "{before}");
    let plan = run(&mut s, "audit.fix", json!({"target": otf, "profile": "strict", "checks": checks, "safeOnly": false, "dryRun": true}));
    let fields = plan["planned"].as_array().unwrap().iter().find(|c| c["command"] == "tables.recalculate").map(|c| c["params"]["fields"].clone());
    let fields = fields.unwrap_or_else(|| panic!("{plan}"));
    assert!(fields.as_array().unwrap().contains(&json!("CFF.FontBBox")) && fields.as_array().unwrap().contains(&json!("CFF.isFixedPitch")), "{plan}");

    let r = run(&mut s, "tables.recalculate", json!({"font": otf, "fields": ["CFF.FontBBox", "CFF.isFixedPitch"], "inPlace": true}));
    let changed: Vec<&str> = r["changed"].as_array().unwrap().iter().map(|c| c["field"].as_str().unwrap()).collect();
    assert_eq!(changed, ["CFF.FontBBox", "CFF.isFixedPitch"], "{r}");
    let out = read(&otf);
    assert_eq!(cff_top_ints(&out, CFF_FONT_BBOX).unwrap(), compiled_box, "the compiler's box again");
    assert_eq!(cff_top_ints(&out, CFF_IS_FIXED_PITCH).unwrap().map(|v| v[0]).unwrap_or(0), fixed);
    for (tag, bytes) in &original.tables {
        // head differs in its checksum adjustment only.
        if tag != b"CFF " && tag != b"head" {
            assert_eq!(out.get(*tag), Some(bytes.as_slice()), "{} is left as it was", String::from_utf8_lossy(tag));
        }
    }
    let after = run(&mut s, "audit.run", json!({"target": otf, "profile": "strict", "checks": checks}));
    assert!(codes(&after).is_empty(), "{after}");
}

#[test]
fn audit_fix_on_the_files_of_a_family_makes_their_family_values_equal() {
    use glyphcraft_tables::patch::read_field;
    let dir = scratch("family-sync");
    let (mut s, regular_path) = exported(&dir);
    let number = |f: &SfntFont, table: &[u8; 4], name: &str| match read_field(f, *table, name).unwrap() {
        PatchValue::Number(n) => n,
        other => panic!("{name}: {other:?}"),
    };
    let regular = read(&regular_path);
    let ascender = number(&regular, b"hhea", "ascender");
    let underline = number(&regular, b"post", "underlinePosition");
    // A bold with a higher ascender and a lower underline.
    let bold = patch(&regular, b"hhea", &[("ascender", ascender + 50.0)]);
    let bold = patch(&bold, b"post", &[("underlinePosition", underline - 40.0)]);
    let bold_path = dir.join("Bold.ttf");
    save(&bold_path, &bold);
    let checks = json!(["check.family.verticalMetrics", "check.family.underlineConsistency"]);
    let target = json!([regular_path, bold_path]);
    let before = run(&mut s, "audit.run", json!({"target": target, "checks": checks}));
    assert_eq!(before["results"].as_array().unwrap().len(), 2, "{before}");
    assert!(s.execute("audit.fix", &json!({"target": target, "checks": checks, "safeOnly": false, "output": dir.join("x.ttf")})).is_err());

    let r = run(&mut s, "audit.fix", json!({"target": target, "checks": checks, "safeOnly": false, "inPlace": true}));
    assert_eq!(r["outputs"].as_array().unwrap().len(), 2, "both files change: {r}");
    assert!(r["applied"].as_array().unwrap().iter().all(|a| a["fix"] == "syncFamilyValues" && a["command"] == "tables.recalculate"), "{r}");
    assert!(r["remaining"]["results"].as_array().unwrap().is_empty(), "{r}");
    let (a, b) = (read(&regular_path), read(&bold_path));
    assert_eq!(number(&a, b"hhea", "ascender"), ascender + 50.0, "the higher ascender wins");
    assert_eq!(number(&b, b"hhea", "ascender"), ascender + 50.0);
    assert_eq!(number(&a, b"post", "underlinePosition"), number(&b, b"post", "underlinePosition"));
    for (font, was) in [(&a, &regular), (&b, &bold)] {
        for (tag, bytes) in &was.tables {
            if !matches!(tag, b"hhea" | b"post" | b"head") {
                assert_eq!(font.get(*tag), Some(bytes.as_slice()), "{} is left as it was", String::from_utf8_lossy(tag));
            }
        }
    }
}

#[test]
fn audit_fix_on_a_file_recompiles_the_cff_table_without_unique_ids() {
    use glyphcraft_tables::patch::{cff_top_ints, set_cff_top_ints};
    let dir = scratch("recompile-cff");
    let mut s = Session::with_document();
    for (glyph, x) in [("A", 60.0), ("B", 80.0), ("C", 100.0)] {
        run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": rect(x, 0.0, 500.0, 700.0)}));
    }
    let otf = dir.join("Font.otf");
    run(&mut s, "file.exportStatic", json!({"outlines": "cff", "destination": otf, "timestamp": 0}));
    let original = read(&otf);
    save(&otf, &set_cff_top_ints(&original, 13, &[4_000_123]).unwrap());
    let checks = json!(["check.tables.cffUniqueIds"]);
    assert_eq!(fixable(&mut s, &otf, &["check.tables.cffUniqueIds"]), [("check.tables.cffUniqueIds".to_string(), "unique-id".to_string())]);

    let r = run(&mut s, "audit.fix", json!({"target": otf, "profile": "strict", "checks": checks}));
    let commands: Vec<&str> = r["applied"].as_array().unwrap().iter().map(|a| a["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["tables.recompileCff"], "{r}");
    assert_eq!(r["applied"][0]["result"]["removedKeys"], json!(["UniqueID"]), "{r}");
    assert_eq!(pairs(&r["remaining"]), Vec::<(String, String)>::new());
    let fixed = read(Path::new(r["output"].as_str().unwrap()));
    assert_eq!(cff_top_ints(&fixed, 13).unwrap(), None);
    // The outlines are those the compiler wrote.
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
    let draw = |font: &SfntFont| -> Vec<Vec<String>> {
        let bytes = glyphcraft_tables::write(font, &WriteOptions { order: TableOrder::Keep }).unwrap();
        let f = skrifa::FontRef::new(&bytes).unwrap();
        let outlines = skrifa::MetadataProvider::outline_glyphs(&f);
        // `get` also answers past the last glyph, so the count comes from `maxp`, and the
        // CharStrings INDEX (Top DICT operator 17) must hold exactly that many.
        let count = skrifa::raw::TableProvider::maxp(&f).unwrap().num_glyphs();
        let at = usize::try_from(cff_top_ints(font, 17).unwrap().unwrap()[0]).unwrap();
        let cff = font.get(*b"CFF ").unwrap();
        assert_eq!(u16::from_be_bytes([cff[at], cff[at + 1]]), count, "the CharStrings count");
        (0..u32::from(count))
            .map(|g| outlines.get(skrifa::GlyphId::new(g)).unwrap())
            .map(|glyph| {
                let mut pen = Pen::default();
                glyph
                    .draw(
                        skrifa::outline::DrawSettings::unhinted(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default()),
                        &mut pen,
                    )
                    .unwrap();
                pen.0
            })
            .collect()
    };
    assert_eq!(draw(&fixed), draw(&original));
}

/// The format 0 pairs of the `kern` table of `bytes`, as glyph names.
fn kern_pairs(bytes: &[u8]) -> Vec<(String, String, i16)> {
    use skrifa::raw::TableProvider;
    use skrifa::raw::tables::kern::SubtableKind;
    let font = skrifa::raw::FontRef::new(bytes).unwrap();
    let post = font.post().unwrap();
    let name = |g: skrifa::raw::types::GlyphId16| post.glyph_name(g).unwrap().to_string();
    let mut out = Vec::new();
    for subtable in font.kern().unwrap().subtables() {
        if let Ok(SubtableKind::Format0(t)) = subtable.unwrap().kind() {
            out.extend(t.pairs().iter().map(|p| (name(p.left()), name(p.right()), p.value())));
        }
    }
    out.sort();
    out
}

#[test]
fn audit_fix_regenerate_kern_rebuilds_the_kern_table_from_gpos() {
    let dir = scratch("regenerate-kern");
    let mut s = Session::with_document();
    for (g, x) in [("A", 60.0), ("V", 40.0), ("T", 30.0), ("o", 50.0)] {
        run(&mut s, "path.addPath", json!({"glyph": g, "nodes": rect(x, 0.0, 500.0, 700.0)}));
    }
    run(&mut s, "glyph.newGlyph", json!({"name": "A.alt"}));
    run(&mut s, "path.addPath", json!({"glyph": "A.alt", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": -80}));
    run(&mut s, "kerning.setPair", json!({"left": "T", "right": "o", "value": -60}));
    run(&mut s, "kerning.setPair", json!({"left": "A", "right": "A.alt", "value": -30}));
    let ttf = dir.join("Font.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));

    // A kern table that kerns A.alt, which has no cmap entry.
    let bytes = std::fs::read(&ttf).unwrap();
    let sk = skrifa::FontRef::new(&bytes).unwrap();
    let a = skrifa::MetadataProvider::charmap(&sk).map('A').unwrap().to_u32() as u16;
    let post = skrifa::raw::TableProvider::post(&sk).unwrap();
    let alt = (0..u16::MAX).find(|&g| post.glyph_name(skrifa::raw::types::GlyphId16::new(g)) == Some("A.alt")).unwrap();
    let mut font = read(&ttf);
    font.insert(*b"kern", glyphcraft_compile::kern_table::encode(&[((a, alt), -30i16)].into_iter().collect()));
    save(&ttf, &font);
    let check = "check.kerning.kernTable";

    // The check offers the delete first and regeneration second.
    let doc = run(&mut s, "audit.run", json!({"target": ttf, "profile": "strict", "checks": [check]}));
    let result = doc["results"].as_array().unwrap().iter().find(|r| r["code"] == "kern-non-character-glyphs").expect("the stray pair is reported");
    assert_eq!(result["fix"]["id"], "dropTables");
    let alternative = &result["fix"]["alternatives"][0];
    assert_eq!(alternative["id"], "regenerateKern");
    assert_eq!(alternative["available"], true);
    assert_eq!(alternative["params"]["fixes"], json!(["regenerateKern"]));

    // Without `fixes` the first fix is planned; a list naming none of them skips the result.
    let dry = run(&mut s, "audit.fix", json!({"target": ttf, "profile": "strict", "checks": [check], "safeOnly": false, "dryRun": true}));
    assert_eq!(dry["planned"][0]["fix"], "dropTables");
    let none = run(
        &mut s,
        "audit.fix",
        json!({"target": ttf, "profile": "strict", "checks": [check], "safeOnly": false, "dryRun": true, "fixes": ["patchTable"]}),
    );
    assert_eq!(none["planned"], json!([]));
    assert_eq!(none["skipped"][0]["check"], check);

    let r = run(&mut s, "audit.fix", json!({"target": ttf, "profile": "strict", "checks": [check], "safeOnly": false, "fixes": ["regenerateKern"]}));
    let commands: Vec<&str> = r["applied"].as_array().unwrap().iter().map(|a| a["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["tables.regenerateKern"]);
    assert_eq!(r["applied"][0]["result"]["pairs"], 2);
    assert_eq!(r["applied"][0]["result"]["unencoded"], 1);
    let output = PathBuf::from(r["output"].as_str().unwrap());
    let expected = vec![("A".to_string(), "V".to_string(), -80i16), ("T".to_string(), "o".to_string(), -60)];
    assert_eq!(kern_pairs(&std::fs::read(&output).unwrap()), expected, "the GPOS pairs of encoded glyphs");
    assert_eq!(pairs(&r["remaining"]), Vec::<(String, String)>::new(), "the check passes after the fix");
    let codes: Vec<&str> = r["remaining"]["results"].as_array().unwrap().iter().map(|r| r["code"].as_str().unwrap()).collect();
    assert_eq!(codes, ["kern-found"]);
}

#[test]
fn tables_regenerate_kern_refuses_a_font_without_gpos_kerning() {
    let dir = scratch("regenerate-kern-none");
    let (mut s, ttf) = exported(&dir);
    let before = std::fs::read(&ttf).unwrap();
    let err = s.execute("tables.regenerateKern", &json!({"font": ttf})).unwrap_err().to_string();
    assert!(err.contains("no GPOS pair kerning"), "{err}");
    assert!(!dir.join("Font.edited.ttf").exists(), "nothing is written");
    assert_eq!(std::fs::read(&ttf).unwrap(), before);
}

/// `font` with the boxes of A and B stored too small.
fn with_small_boxes(path: &Path) -> SfntFont {
    let font = read(path);
    let bytes = std::fs::read(path).unwrap();
    let map = skrifa::FontRef::new(&bytes).unwrap();
    let boxes: Vec<(u16, [i16; 4])> =
        ['A', 'B'].iter().map(|c| (skrifa::MetadataProvider::charmap(&map).map(*c).unwrap().to_u32() as u16, [100, 100, 200, 200])).collect();
    set_glyph_bounds(&font, &boxes).unwrap()
}

#[test]
fn audit_fix_on_a_file_lists_what_remains_under_the_callers_result_cap() {
    let dir = scratch("cap");
    let (mut s, ttf) = exported(&dir);
    save(&ttf, &with_small_boxes(&ttf));
    let call = |cap: u32| json!({"target": ttf, "profile": "strict", "checks": ["check.outlines.pointsOutsideBBox"], "maxResults": cap});
    let codes = |r: &Value| -> Vec<String> { r["results"].as_array().unwrap().iter().map(|x| x["code"].as_str().unwrap().to_string()).collect() };
    let all = codes(&run(&mut s, "audit.run", call(10)));
    assert!(all.len() >= 2, "one result per glyph: {all:?}");
    let few = codes(&run(&mut s, "audit.run", call(1)));
    assert_eq!(few, ["too-many-results"]);

    let mut dry = call(1);
    dry["dryRun"] = json!(true);
    let dry = run(&mut s, "audit.fix", dry);
    assert_eq!(codes(&dry["remaining"]), few, "the cap applies to the report");
    assert_eq!(dry["planned"][0]["command"], "tables.recalculate", "and not to what is fixed: {dry}");
    assert!(s.execute("audit.fix", &json!({"target": ttf, "maxResults": -1})).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn audit_fix_on_files_creates_the_output_folder_and_never_writes_over_an_input() {
    let dir = scratch("places");
    let (mut s, ttf) = exported(&dir);
    save(&ttf, &patch(&read(&ttf), b"hhea", &[("advanceWidthMax", 1.0)]));
    let checks = json!(["check.metrics.maxAdvanceWidth"]);
    let one = run(&mut s, "audit.fix", json!({"target": ttf, "profile": "strict", "checks": checks, "outputDir": dir.join("one/deep")}));
    assert_eq!(one["output"], json!(dir.join("one/deep/Font.fixed.ttf")));
    assert!(dir.join("one/deep/Font.fixed.ttf").exists());
    let family = run(&mut s, "audit.fix", json!({"target": [ttf], "profile": "strict", "checks": checks, "outputDir": dir.join("family")}));
    assert_eq!(family["outputs"], json!([dir.join("family/Font.fixed.ttf")]), "{family}");
    assert!(dir.join("family/Font.fixed.ttf").exists());

    // The input under another spelling is still the input.
    let original = std::fs::read(&ttf).unwrap();
    let spelled = dir.join("one").join("..").join("Font.ttf");
    assert!(s.execute("audit.fix", &json!({"target": ttf, "profile": "strict", "checks": checks, "output": spelled})).is_err());
    assert!(s.execute("tables.recalculate", &json!({"font": ttf, "output": spelled})).is_err());
    assert!(s.execute("audit.fix", &json!({"target": [ttf, spelled], "profile": "strict", "checks": checks, "inPlace": true})).is_err());
    assert_eq!(std::fs::read(&ttf).unwrap(), original);

    // The output of one file of a family is another of its files.
    let other = dir.join("Font.fixed.ttf");
    std::fs::write(&other, &original).unwrap();
    assert!(s.execute("audit.fix", &json!({"target": [ttf, other], "profile": "strict", "checks": checks})).is_err());
    assert_eq!(std::fs::read(&other).unwrap(), original, "an input is never replaced without inPlace");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn audit_fix_copies_a_font_with_nothing_to_fix_to_a_named_output() {
    let dir = scratch("copies");
    let (mut s, ttf) = exported(&dir);
    let original = std::fs::read(&ttf).unwrap();
    let call = |key: &str, value: Value| {
        let mut p = json!({"target": ttf, "profile": "strict", "checks": ["check.metrics.maxAdvanceWidth"]});
        p[key] = value;
        p
    };
    let none = run(&mut s, "audit.fix", call("dryRun", json!(false)));
    assert_eq!(none["output"], Value::Null, "{none}");
    assert!(!dir.join("Font.fixed.ttf").exists());

    let mut dry = call("output", json!(dir.join("copy.ttf")));
    dry["dryRun"] = json!(true);
    run(&mut s, "audit.fix", dry);
    assert!(!dir.join("copy.ttf").exists(), "a dry run writes no copy");

    for (key, value, output) in
        [("output", dir.join("copy.ttf"), dir.join("copy.ttf")), ("outputDir", dir.join("out"), dir.join("out/Font.fixed.ttf"))]
    {
        let r = run(&mut s, "audit.fix", call(key, json!(value)));
        assert_eq!((r["output"].clone(), r["applied"].clone()), (json!(output), json!([])), "{r}");
        assert_eq!(std::fs::read(&output).unwrap(), original, "{key}");
    }
    let mut taken = call("output", json!(dir.join("copy.ttf")));
    taken["noClobber"] = json!(true);
    assert!(s.execute("audit.fix", &taken).is_err());
    assert!(s.execute("audit.fix", &call("output", json!(ttf))).is_err(), "never over the input");

    // A family: every file has its copy in the folder.
    let bold = dir.join("Bold.ttf");
    std::fs::write(&bold, &original).unwrap();
    let mut family = call("outputDir", json!(dir.join("family")));
    family["target"] = json!([ttf, bold]);
    let r = run(&mut s, "audit.fix", family);
    let outputs = [dir.join("family/Font.fixed.ttf"), dir.join("family/Bold.fixed.ttf")];
    assert_eq!(r["outputs"], json!(outputs), "{r}");
    assert!(outputs.iter().all(|o| std::fs::read(o).unwrap() == original));
    assert_eq!(std::fs::read(&ttf).unwrap(), original);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn audit_fix_on_a_family_makes_only_the_fixes_that_fixes_lists() {
    let dir = scratch("family-chosen");
    let (mut s, regular) = exported(&dir);
    let bold = dir.join("Bold.ttf");
    save(&bold, &patch(&read(&regular), b"post", &[("underlinePosition", -333.0)]));
    let call = |fixes: Value| json!({"target": [regular, bold], "checks": ["check.family.underlineConsistency"], "safeOnly": false, "inPlace": true, "fixes": fixes});
    let before = std::fs::read(&bold).unwrap();
    let r = run(&mut s, "audit.fix", call(json!(["cleanNameRecords"])));
    assert_eq!((r["outputs"].clone(), r["applied"].clone()), (json!([]), json!([])), "{r}");
    assert_eq!(r["skipped"][0]["fix"], "syncFamilyValues", "{r}");
    assert_eq!(std::fs::read(&bold).unwrap(), before);
    let r = run(&mut s, "audit.fix", call(json!(["syncFamilyValues"])));
    assert_eq!(r["applied"][0]["fix"], "syncFamilyValues", "{r}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tables_recalculate_leaves_out_the_defaults_a_font_has_no_data_for() {
    let dir = scratch("recalc-partial");
    let (mut s, ttf) = exported(&dir);
    let original = read(&ttf);
    // Without an OS/2 table the other defaults are still recomputed.
    let mut font = patch(&original, b"hhea", &[("advanceWidthMax", 1.0)]);
    font.remove(*b"OS/2");
    let bare = dir.join("Bare.ttf");
    save(&bare, &font);
    let r = run(&mut s, "tables.recalculate", json!({"font": bare}));
    let fields: Vec<&str> = r["changed"].as_array().unwrap().iter().map(|c| c["field"].as_str().unwrap()).collect();
    assert_eq!(fields, ["hhea.advanceWidthMax"], "{r}");
    assert!(s.execute("tables.recalculate", &json!({"font": bare, "fields": ["OS/2.charIndex"]})).is_err(), "named, it is refused");

    // Without outlines (a bitmap font) the head box and the hhea extents say what they said.
    let mut font = original;
    font.remove(*b"glyf");
    font.remove(*b"loca");
    let bitmap = dir.join("Bitmap.ttf");
    save(&bitmap, &font);
    let r = run(&mut s, "tables.recalculate", json!({"font": bitmap}));
    let fields: Vec<&str> = r["changed"].as_array().unwrap().iter().map(|c| c["field"].as_str().unwrap()).collect();
    assert!(!fields.iter().any(|f| f.starts_with("head.") || *f == "hhea.xMaxExtent"), "{r}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tables_rebuild_cmap_refuses_a_symbol_font_and_name_changes_count_records() {
    let dir = scratch("symbol");
    let (mut s, ttf) = exported(&dir);
    let mut font = read(&ttf);
    // One Windows symbol subtable (3, 0) of format 6, mapping U+F041 to glyph 1.
    let words = |list: &[u16]| list.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
    font.insert(*b"cmap", [words(&[0, 1, 3, 0, 0, 12]), words(&[6, 12, 0, 0xF041, 1, 1])].concat());
    // Two PostScript names: the Unicode one is trimmed and then replaced by the Windows one.
    font.insert(*b"name", name_table(&[(0, 6, " Old-Name "), (3, 1, "Sym"), (3, 6, "Sym-Regular")]));
    save(&ttf, &font);
    assert!(s.execute("tables.rebuildCmap", &json!({"font": ttf})).is_err(), "the rebuilt cmap would map nothing");
    assert!(!dir.join("Font.fixed.ttf").exists());

    let r = run(&mut s, "tables.cleanNameRecords", json!({"font": ttf}));
    assert_eq!((r["removed"].clone(), r["changed"].clone()), (json!(0), json!(1)), "one record changed, twice: {r}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Without names in `post` the checks call glyph 36 `gid36` and the outline commands `glyph00036`.
#[test]
fn outline_repairs_reach_the_glyphs_of_a_font_without_names() {
    let dir = scratch("nameless");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 300.0, 300.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(200.0, 200.0, 500.0, 500.0)}));
    let ttf = dir.join("Nameless.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "removeOverlap": false, "timestamp": 0}));
    let mut font = read(&ttf);
    let mut post = font.get(*b"post").unwrap().to_vec();
    post.truncate(32);
    post[..4].copy_from_slice(&[0, 3, 0, 0]);
    font.insert(*b"post", post);
    save(&ttf, &font);

    let overlaps = |r: &Value| -> Vec<String> {
        let list = r["results"].as_array().unwrap().iter().filter(|x| x["check"] == "check.outlines.overlap");
        list.map(|x| x["location"]["glyph"].as_str().unwrap().to_string()).collect()
    };
    let checks = json!(["check.outlines.overlap"]);
    let found = overlaps(&run(&mut s, "audit.run", json!({"target": ttf, "checks": checks})));
    assert_eq!(found.len(), 1, "{found:?}");

    let fixed = dir.join("Fixed.ttf");
    let r = run(&mut s, "audit.fix", json!({"target": ttf, "checks": checks, "safeOnly": false, "output": fixed}));
    assert!(fixed.exists() && overlaps(&r["remaining"]).is_empty(), "{r}");

    let cleaned = dir.join("Cleaned.ttf");
    let r = run(&mut s, "audit.checkOutlines", json!({"target": ttf, "fix": true, "output": cleaned}));
    assert_eq!(r["fix"]["changed"], json!(found), "the glyph has the name its finding gives");
    assert!(cleaned.exists() && overlaps(&r["remaining"]).is_empty(), "{r}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A code font with a few glyphs of another width: the export marks it as the check asks, and the repair leaves the marks.
/// What the font says itself wins at the export.
#[test]
fn the_export_the_check_and_the_repair_agree_on_a_monospaced_font() {
    let dir = scratch("monospace");
    let checks = json!(["check.metrics.monospaceFlags"]);
    let flags = |path: &Path| {
        let font = read(path);
        let field = |table: &[u8; 4], name: &str| glyphcraft_tables::patch::read_field(&font, *table, name).unwrap();
        let PatchValue::Text(panose) = field(b"OS/2", "panose") else { panic!() };
        (field(b"post", "isFixedPitch"), panose.split(' ').nth(3).map(str::to_string))
    };
    // (the width of m, whether the font states that it isn't monospaced, the flag, the proportion)
    for (wide, stated, fixed, proportion) in [(600.0, false, 1.0, "9"), (900.0, false, 0.0, "0"), (600.0, true, 0.0, "0")] {
        let mut s = Session::with_document();
        s.edit("letters", |font| {
            for c in '!'..='~' {
                if font.glyphs.iter().all(|g| !g.unicodes.contains(&u32::from(c))) {
                    font.add_glyph(&format!("uni{:04X}", u32::from(c)), vec![u32::from(c)], 600.0)?;
                }
            }
            let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
            for name in names {
                font.glyph_mut(&name)?.layers[0].width = match name.as_str() {
                    "m" => wide,
                    "Q" | "at" | "uni0040" => 700.0,
                    _ => 600.0,
                };
            }
            if stated {
                let off = glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::int(0));
                std::sync::Arc::make_mut(&mut font.info).params.set("isFixedPitch", off);
            }
            Ok(())
        })
        .unwrap();
        let ttf = dir.join("Mono.ttf");
        run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
        let exported = (PatchValue::Number(fixed), Some(proportion.to_string()));
        assert_eq!(flags(&ttf), exported, "m {wide}, stated {stated}");
        if stated {
            continue;
        }
        let r = run(&mut s, "audit.run", json!({"target": ttf, "profile": "strict", "checks": checks}));
        let asks = |code: &str| r["results"].as_array().unwrap().iter().any(|x| x["code"] == code);
        assert!(!["mono-bad-panose", "mono-bad-is-fixed-pitch", "bad-is-fixed-pitch", "bad-panose"].into_iter().any(asks), "{r}");
        run(&mut s, "tables.recalculate", json!({"font": ttf, "fields": ["post.isFixedPitch", "OS/2.panose"], "inPlace": true}));
        assert_eq!(flags(&ttf), exported, "repaired, m {wide}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Zones that overlap by the check of the source are those the export stops for; two that are one, or that touch, are none.
#[test]
fn the_check_and_the_export_agree_on_overlapping_zones() {
    use glyphcraft_audit::{AuditContext, Config, NoServices, SourceCtx, audit_source, select};
    let cases: [(&[(f64, f64)], usize); 6] = [
        (&[(500.0, 16.0), (500.0, 16.0)], 0),
        (&[(500.0, 16.0), (516.0, 10.0)], 0),
        (&[(500.0, 16.0), (700.0, 10.0)], 0),
        (&[(500.0, 16.0), (510.0, 16.0)], 1),
        (&[(500.0, 16.0), (500.0, 12.0)], 1),
        (&[(500.0, 100.0), (510.0, 5.0), (560.0, 5.0)], 2),
    ];
    for (zones, overlaps) in cases {
        let mut font = glyphcraft_model::Font::new("Zones");
        let master = &mut std::sync::Arc::make_mut(&mut font.masters)[0];
        master.metric_values = Default::default();
        master.zones = zones.iter().map(|(pos, size)| glyphcraft_model::AlignmentZone { pos: *pos, size: *size }).collect();
        let audit = AuditContext::new(&font);
        let checks = select(None, &["check.hinting.zonesOverlapInSource"], &[]);
        let report = audit_source(&SourceCtx { audit: &audit, services: &NoServices }, &checks, &Config::default());
        let checked = report.findings.iter().filter(|f| f.code == "zones-overlap" && f.data["gap"] < 0.0).count();
        let exported = glyphcraft_hinting::validate_font_hints(&font, &font.masters[0].id).unwrap();
        let exported = exported.iter().filter(|f| f.rule == "zones.overlap").count();
        assert_eq!((checked, exported), (overlaps, overlaps), "{zones:?}");
    }
}
