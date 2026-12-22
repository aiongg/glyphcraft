//! Feature files compiled and compared with the tables two reference test suites expect of them
//! (P12.tests.5): fontTools' feaLib files, and fea-rs's own files, valid and invalid. The files are
//! of a later source than the fea-rs release compiled with, so what is under test is the layer
//! around it (`crates/fea`: the pre-checks, the lifted statements, what the release compiles in
//! another way, the variable values, `BASE`, the names).
//!
//! The way each file is compiled follows the suites: from fontTools `Tests/feaLib/builder_test.py`
//! (commit 9d3adb44, MIT License, Copyright (c) 2017 Just van Rossum) the glyph order, read from
//! that file, and the axes of the `variable_` files; from fea-rs `src/util/ttx.rs` (fontc commit
//! 4504578c, Apache License 2.0) the file name rules and the lookups its test feature writer adds.
//! The files themselves are read from `corpus/`; the tests are skipped without it.
//!
//! Every file that differs is listed in one failure, by name, with the first difference of each
//! table. A difference that is a choice of ours has a row in [`ACCEPTED`]. `Debg` tables are not
//! compared: ours follows feaLib's form, not fea-rs's (`crates/fea/src/debug.rs`, which has its
//! own tests).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use glyphcraft_fea::{
    Anchor, CompileRequest, Compiled, Diagnostic, FeatureKey, GeneratedLookup, GeneratedLookups, GeneratedRules, GlyphId16, GlyphOrder, GlyphPair,
    LookupFlags, Value, VirtualFiles,
};
use glyphcraft_features::fea_variable::{FeatureAxes, FeatureAxis};
use glyphcraft_features::var_info::VariableFeatures;
use glyphcraft_model::AxisRange;
use glyphcraft_tables::layout_rules::layout_rules;
use glyphcraft_tables::sfnt::tag_str;
use glyphcraft_tables::ttx::{self, DumpOptions, Element, ImportOptions, fixed_to_str, num2binary};
use glyphcraft_tables::{Flavour, SfntFont, Tag};

const FEALIB: &str = "fonttools/Tests/feaLib";
const FEA_RS: &str = "fontc/fea-rs/test-data/compile-tests/mini-latin";

/// The differences that are meant: suite, file, how the message starts, why. A row whose
/// difference no longer shows fails the test, so that the list stays true.
const ACCEPTED: &[(&str, &str, &str, &str)] = &[
    (FEALIB, "cid_range", "does not compile", "glyph orders are by name, so a CID never names a glyph (row fea.cid)"),
    (
        FEALIB,
        "GPOS_2",
        r#"GPOS/FeatureList/FeatureRecord[0]/Feature/LookupListIndex[0]: expected index="0" value="1", found index="0" value="0""#,
        LOOKUP_ORDER,
    ),
    (
        FEALIB,
        "identical_feature_lookups",
        r#"GSUB/FeatureList/FeatureRecord[0]/Feature/LookupListIndex[0]: expected index="0" value="1", found index="0" value="0""#,
        LOOKUP_ORDER,
    ),
    (
        FEALIB,
        "STAT_test",
        "does not compile: ElidedFallbackNameID 3 must name a record",
        "the code is compiled without the font's own names, which feaLib's test has",
    ),
    (FEA_RS, "contextual_ligature_class_conflict", "GSUB/LookupList/Lookup[0]/ChainContextSubst[", ONE_RULE_EACH),
    (FEA_RS, "contextual_single_sub_class_conflict", "GSUB/LookupList/Lookup[0]/ChainContextSubst[", ONE_RULE_EACH),
    (FEALIB, "bug1196", "name: missing nameID=0 platformID=1 platEncID=1 langID=0xb", MAC_JAPANESE),
    (FEALIB, "bug1196", "name: missing nameID=9 platformID=1 platEncID=1 langID=0xb", MAC_JAPANESE),
    (FEALIB, "spec8c", "name: missing nameID=256 platformID=1 platEncID=1 langID=0xc", MAC_JAPANESE),
];
const LOOKUP_ORDER: &str = "fea-rs lists a feature's lookups in order, which changes nothing: lookups apply in lookup order";
const ONE_RULE_EACH: &str = "a class whose glyphs do not all fit an earlier rule's in-line lookup is written as a rule for each glyph or ligature, each with \
    the lookup it fits (row fea.gsub6.inlineSingle)";
const MAC_JAPANESE: &str = "fea-rs writes Macintosh names in the Roman encoding only";

/// feaLib's files that fea-rs's run over its copies leaves out, for syntax it lacks or
/// differences not looked into (`IGNORED_TESTS` in its `src/util/ttx.rs`).
const LEFT_OUT_BY_FEA_RS: [&str; 6] = ["AlternateChained", "GSUB_6", "GSUB_8", "contextual_merge_alternate", "identical_feature_lookups", "spec8a_2"];

/// The tables compared element by element.
const LAYOUT: [Tag; 5] = [*b"GSUB", *b"GPOS", *b"GDEF", *b"BASE", *b"STAT"];

fn suite(path: &str) -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus").join(path);
    if dir.is_dir() {
        return Some(dir);
    }
    eprintln!("corpus/{path} absent: skipped (cargo xtask corpus --fetch)");
    None
}

/// The `.fea` files of `dir` with a file of the same name ending in `beside`, sorted.
fn stems(dir: &Path, beside: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "fea") && p.with_extension(beside).is_file())
        .map(|p| p.file_stem().unwrap().to_str().unwrap().to_string())
        .collect();
    out.sort();
    out
}

// ── Compiling a file as its suite does ─────────────────────────────────────────────────────────

/// `wght` 200 to 1000 and `wdth` 100 to 200, each with its default at the minimum.
fn axes() -> VariableFeatures {
    let axis = |tag: &str, name: &str, default: f64, maximum: f64| {
        let range = AxisRange { minimum: default, default, maximum };
        FeatureAxis { tag: tag.into(), name: name.into(), internal: range, external: range, map: Vec::new() }
    };
    let axes = FeatureAxes { axes: vec![axis("wght", "Weight", 200.0, 1000.0), axis("wdth", "Width", 100.0, 200.0)], masters: Vec::new() };
    VariableFeatures::for_axes(&axes).unwrap()
}

/// The lookups fea-rs's test feature writer adds: one kerning pair and one mark attachment.
fn provider() -> GeneratedLookups {
    let glyph = GlyphId16::new;
    let anchor = |x: i16, y: i16| Anchor { x: x.into(), y: y.into() };
    let pair = GlyphPair { left: glyph(20), right: glyph(21), value: Value { x_advance: Some(5i16.into()), ..Value::default() } };
    let kern = GeneratedLookup {
        class: String::new(),
        flags: LookupFlags::default(),
        filter_set: None,
        rules: GeneratedRules::Pair { glyph_pairs: vec![pair], class_pairs: Vec::new() },
        joined: false,
    };
    let mark = GeneratedLookup {
        class: "derp".into(),
        flags: LookupFlags(LookupFlags::IGNORE_MARKS),
        filter_set: None,
        rules: GeneratedRules::MarkToBase { marks: vec![(glyph(116), anchor(101, 102))], bases: vec![(glyph(36), anchor(11, 13))] },
        joined: false,
    };
    // None of the files that use it declares a language system.
    let key = |feature: &[u8; 4]| FeatureKey {
        feature: glyphcraft_fea::Tag::new(feature),
        script: glyphcraft_fea::Tag::new(b"DFLT"),
        language: glyphcraft_fea::Tag::new(b"dflt"),
    };
    GeneratedLookups {
        lookups: vec![kern, mark],
        features: BTreeMap::from([(key(b"kern"), vec![0]), (key(b"mark"), vec![1])]),
        ..GeneratedLookups::default()
    }
}

fn compile(dir: &Path, stem: &str, order: &GlyphOrder, axes: &VariableFeatures) -> Result<Compiled, Vec<Diagnostic>> {
    let name = format!("{stem}.fea");
    let text = std::fs::read_to_string(dir.join(&name)).unwrap();
    let files = VirtualFiles::new(&name, &text).unwrap().with_include_dir(dir.to_path_buf());
    let generated = provider();
    let mut req = CompileRequest::new(&files, order);
    if stem.contains("variable") || stem.contains("variation") {
        req.variations = Some(axes);
    }
    if stem.contains("provider") {
        req.generated = Some(&generated);
    }
    glyphcraft_fea::compile(&req)
}

// ── Comparing with the expected dump ───────────────────────────────────────────────────────────

/// A font with `maxp` and a `post` table that names the glyphs of `order`, which is all the
/// dump and the import of the layout tables need.
fn font_of(order: &GlyphOrder) -> SfntFont {
    let count = u16::try_from(order.len()).unwrap();
    let mut maxp = vec![0, 0, 0x50, 0];
    maxp.extend(count.to_be_bytes());
    let mut post = vec![0, 2, 0, 0];
    post.resize(32, 0);
    post.extend(count.to_be_bytes());
    // Every name is a string of the table's own, after the 258 standard ones.
    post.extend((0..count).flat_map(|i| (258 + i).to_be_bytes()));
    for name in order.names() {
        post.push(u8::try_from(name.len()).unwrap());
        post.extend(name.as_bytes());
    }
    let mut font = SfntFont::new(Flavour::TrueType);
    font.insert(*b"maxp", maxp);
    font.insert(*b"post", post);
    font
}

fn compiled_font(c: &Compiled, order: &GlyphOrder) -> SfntFont {
    let mut font = font_of(order);
    for (tag, bytes) in [(b"GSUB", &c.gsub), (b"GPOS", &c.gpos), (b"GDEF", &c.gdef), (b"BASE", &c.base), (b"STAT", &c.stat), (b"name", &c.name)] {
        if let Some(bytes) = bytes {
            font.insert(*tag, bytes.clone());
        }
    }
    font
}

/// The compared tables of `font` as an element tree.
fn tree(font: &SfntFont) -> Result<Element, String> {
    let tables: Vec<Tag> = LAYOUT.into_iter().chain([*b"name"]).filter(|t| font.get(*t).is_some()).collect();
    if tables.is_empty() {
        // An empty list would dump every table.
        return Ok(Element::default());
    }
    let text = ttx::dump(font, &DumpOptions { tables, strict: true, ..DumpOptions::default() }).map_err(|e| e.to_string())?;
    ttx::parse(&text).map_err(|e| e.to_string())
}

fn attributes(e: &Element) -> String {
    e.attributes.iter().map(|(k, v)| format!("{k}={v:?}")).collect::<Vec<_>>().join(" ")
}

/// Where `got` first differs from `want`, comments aside, as a path of element names.
fn first_difference(want: &Element, got: &Element, above: &str) -> Option<String> {
    let index = want.attribute("index").map(|i| format!("[{i}]")).unwrap_or_default();
    let path = format!("{above}{}{index}", want.name);
    if want.name != got.name {
        return Some(format!("{path}: found {} {}", got.name, attributes(got)));
    }
    if want.attributes != got.attributes {
        return Some(format!("{path}: expected {}, found {}", attributes(want), attributes(got)));
    }
    if want.text.trim() != got.text.trim() {
        return Some(format!("{path}: expected {:?}, found {:?}", want.text.trim(), got.text.trim()));
    }
    let below = format!("{path}/");
    if let Some(found) = want.children.iter().zip(&got.children).find_map(|(w, g)| first_difference(w, g, &below)) {
        return Some(found);
    }
    let (w, g) = (want.children.len(), got.children.len());
    (w != g).then(|| format!("{path}: expected {w} elements, found {g}"))
}

/// Whether the rules a difference in `GSUB` or `GPOS` leaves are the same, as a hint.
fn rules_hint(tag: Tag, ours: &SfntFont, expected: &SfntFont) -> &'static str {
    let (gsub, gpos) = (&tag == b"GSUB", &tag == b"GPOS");
    if !gsub && !gpos {
        return "";
    }
    match (layout_rules(ours, gsub, gpos), layout_rules(expected, gsub, gpos)) {
        (Ok(a), Ok(b)) if a == b => " (the rules listed per glyph are the same)",
        (Ok(_), Ok(_)) => " (the rules differ)",
        _ => "",
    }
}

/// The name records by their four ids.
fn names(root: &Element) -> BTreeMap<String, String> {
    let records = root.child("name").map(|t| t.children.as_slice()).unwrap_or_default();
    let key = |r: &Element| ["nameID", "platformID", "platEncID", "langID"].map(|k| format!("{k}={}", r.attribute(k).unwrap_or("?"))).join(" ");
    records.iter().map(|r| (key(r), r.text.trim().to_string())).collect()
}

/// What differs between two sets of values, one line each.
fn value_differences(prefix: &str, want: &BTreeMap<String, String>, got: &BTreeMap<String, String>) -> Vec<String> {
    let keys: BTreeSet<&String> = want.keys().chain(got.keys()).collect();
    keys.into_iter()
        .filter_map(|k| match (want.get(k), got.get(k)) {
            (Some(w), Some(g)) if w == g => None,
            (Some(w), Some(g)) => Some(format!("{prefix}{k}: expected {w:?}, found {g:?}")),
            (Some(w), None) => Some(format!("{prefix}missing {k} {w:?}")),
            (None, g) => Some(format!("{prefix}not expected {k} {:?}", g.map(String::as_str).unwrap_or_default())),
        })
        .collect()
}

/// Whether a field's text is anything but zero: feaLib writes 0 for the fields a block leaves out.
fn is_set(value: &str) -> bool {
    value.chars().any(|c| !"0. ".contains(c))
}

/// The fields of the expected `head`, `hhea`, `vhea` and `OS/2` that the code set.
fn expected_fields(root: &Element) -> BTreeMap<String, String> {
    // What feaLib's empty tables hold whatever the code says.
    const FIXED: [&str; 6] = ["tableVersion", "version", "checkSumAdjustment", "magicNumber", "created", "modified"];
    let mut out = BTreeMap::new();
    for table in ["head", "hhea", "vhea", "OS_2"] {
        let Some(element) = root.child(table) else { continue };
        let panose = element.children.iter().filter(|c| c.name == "panose").flat_map(|c| &c.children);
        for field in element.children.iter().chain(panose) {
            let Some(value) = field.attribute("value") else { continue };
            if !FIXED.contains(&field.name.as_str()) && is_set(value) {
                out.insert(format!("{table}/{}", field.name), value.to_string());
            }
        }
    }
    out
}

/// The same fields as the compile gives them.
fn compiled_fields(c: &Compiled) -> BTreeMap<String, String> {
    const PANOSE: [&str; 10] =
        ["bFamilyType", "bSerifStyle", "bWeight", "bProportion", "bContrast", "bStrokeVariation", "bArmStyle", "bLetterForm", "bMidline", "bXHeight"];
    let mut out: Vec<(String, String)> = Vec::new();
    out.extend(c.head.font_revision.map(|v| ("head/fontRevision".to_string(), fixed_to_str(v, 16))));
    for (table, m) in [("hhea", &c.hhea), ("vhea", &c.vhea)] {
        for (field, value) in [
            ("ascent", m.ascender),
            ("descent", m.descender),
            ("lineGap", m.line_gap),
            ("caretSlopeRise", m.caret_slope_rise),
            ("caretSlopeRun", m.caret_slope_run),
            ("caretOffset", m.caret_offset),
        ] {
            out.extend(value.map(|v| (format!("{table}/{field}"), v.to_string())));
        }
    }
    let o = &c.os2;
    for (field, value) in [
        ("usWeightClass", o.weight_class.map(i32::from)),
        ("usWidthClass", o.width_class.map(i32::from)),
        ("sFamilyClass", o.family_class.map(i32::from)),
        ("sTypoAscender", o.typo_ascender.map(i32::from)),
        ("sTypoDescender", o.typo_descender.map(i32::from)),
        ("sTypoLineGap", o.typo_line_gap.map(i32::from)),
        ("usWinAscent", o.win_ascent.map(i32::from)),
        ("usWinDescent", o.win_descent.map(i32::from)),
        ("sxHeight", o.x_height.map(i32::from)),
        ("sCapHeight", o.cap_height.map(i32::from)),
    ] {
        out.extend(value.map(|v| (format!("OS_2/{field}"), v.to_string())));
    }
    out.extend(o.fs_type.map(|v| ("OS_2/fsType".to_string(), num2binary(u64::from(v), 16))));
    out.extend(o.vendor_id.map(|v| ("OS_2/achVendID".to_string(), v.to_string())));
    out.extend(o.panose.into_iter().flat_map(|p| PANOSE.into_iter().zip(p)).map(|(f, v)| (format!("OS_2/{f}"), v.to_string())));
    let words = |name: &'static str, list: Vec<u32>| (1..).zip(list).map(move |(i, v)| (format!("OS_2/{name}{i}"), num2binary(u64::from(v), 32)));
    out.extend(words("ulUnicodeRange", o.unicode_range.map(Vec::from).unwrap_or_default()));
    out.extend(words("ulCodePageRange", o.code_page_range.map(Vec::from).unwrap_or_default()));
    out.into_iter().filter(|(_, v)| is_set(v)).collect()
}

/// Everything in which the compiled tables differ from the expected dump `text`.
fn differences(text: &str, compiled: &Compiled, order: &GlyphOrder) -> Vec<String> {
    let want = match ttx::parse(text) {
        Ok(root) => root,
        Err(e) => return vec![format!("the expected dump cannot be read: {e}")],
    };
    let ours = compiled_font(compiled, order);
    let got = match tree(&ours) {
        Ok(root) => root,
        Err(e) => return vec![format!("the compiled tables cannot be dumped: {e}")],
    };
    // The expected tables compiled from their text and dumped again: equal to ours means that
    // only the text is written in another way, as older versions of ttx do.
    let options = ImportOptions { tables: LAYOUT.to_vec(), keep_bounds: true };
    let expected = ttx::import(font_of(order), text, &options).ok();
    let dumped_again = expected.as_ref().and_then(|f| tree(f).ok());
    let mut out = Vec::new();
    for tag in LAYOUT {
        let name = tag_str(tag);
        match (want.child(&name), got.child(&name)) {
            (None, None) => {}
            (Some(_), None) => out.push(format!("{name}: missing")),
            (None, Some(_)) => out.push(format!("{name}: not expected")),
            (Some(w), Some(g)) => {
                let Some(difference) = first_difference(w, g, "") else { continue };
                if dumped_again.as_ref().and_then(|t| t.child(&name)).is_some_and(|w| first_difference(w, g, "").is_none()) {
                    continue;
                }
                let hint = expected.as_ref().map_or("", |f| rules_hint(tag, &ours, f));
                out.push(format!("{difference}{hint}"));
            }
        }
    }
    let mut want_names = names(&want);
    // Name ids 1 to 6 are the compiler's own: the block's are dropped with a warning (row
    // fea.table.name.reserved).
    want_names.retain(|k, _| !(1..=6).any(|id| k.starts_with(&format!("nameID={id} "))));
    out.extend(value_differences("name: ", &want_names, &names(&got)));
    out.extend(value_differences("", &expected_fields(&want), &compiled_fields(compiled)));
    out
}

// ── The report ─────────────────────────────────────────────────────────────────────────────────

/// What `check` finds in one file; a panic counts as a finding, so that it hides no other file.
fn guarded(check: impl FnOnce() -> Vec<String>) -> Vec<String> {
    catch_unwind(AssertUnwindSafe(check)).unwrap_or_else(|_| vec!["panicked (message above)".into()])
}

/// Fails with every finding that [`ACCEPTED`] does not cover, and every row of it that no
/// longer applies.
fn report(suite: &str, files: usize, found: &[(String, String)]) {
    let covers = |row: &(&str, &str, &str, &str), file: &str, message: &str| row.0 == suite && row.1 == file && message.starts_with(row.2);
    let mut lines: Vec<String> = Vec::new();
    for (file, message) in found {
        if ACCEPTED.iter().any(|row| covers(row, file, message)) {
            continue;
        }
        let hint = if suite == FEALIB && LEFT_OUT_BY_FEA_RS.contains(&file.as_str()) { " [fea-rs's own run leaves this file out]" } else { "" };
        lines.push(format!("{file}.fea: {message}{hint}"));
    }
    for row in ACCEPTED.iter().filter(|row| row.0 == suite && !found.iter().any(|(f, m)| covers(row, f, m))) {
        lines.push(format!("{}.fea: the accepted difference `{}` ({}) no longer shows: take its row out of ACCEPTED", row.1, row.2, row.3));
    }
    let differing: BTreeSet<&String> = found.iter().map(|(f, _)| f).collect();
    eprintln!("{suite}: {files} files, {} as expected, {} accepted or listed", files - differing.len(), differing.len());
    assert!(lines.is_empty(), "{suite}: {} findings in {files} files:\n{}", lines.len(), lines.join("\n"));
}

/// Compiles every file of `dir` that has an expected dump and compares the two.
fn compare_with_dumps(suite: &str, dir: &Path, order: &GlyphOrder, fewest: usize) {
    let axes = axes();
    let stems = stems(dir, "ttx");
    assert!(stems.len() >= fewest, "only {} files with a dump in {}", stems.len(), dir.display());
    let mut found = Vec::new();
    for stem in &stems {
        let messages = guarded(|| match compile(dir, stem, order, &axes) {
            Ok(compiled) => differences(&std::fs::read_to_string(dir.join(format!("{stem}.ttx"))).unwrap(), &compiled, order),
            Err(d) => {
                let first = d.iter().find(|d| d.is_error()).or(d.first()).map(|d| d.message.as_str()).unwrap_or("no message");
                vec![format!("does not compile: {first}")]
            }
        });
        found.extend(messages.into_iter().map(|m| (stem.clone(), m)));
    }
    report(suite, stems.len(), &found);
}

/// The glyph order of fea-rs's files: one name a line.
fn mini_latin_order(dir: &Path) -> GlyphOrder {
    let text = std::fs::read_to_string(dir.join("glyph_order.txt")).unwrap();
    GlyphOrder::new(text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()).unwrap()
}

#[test]
fn fealib_files_compile_to_the_tables_fealib_expects() {
    let Some(dir) = suite(FEALIB) else { return };
    // The names in `makeTTFont`, then the CIDs 800 to 1001 as it names them.
    let source = std::fs::read_to_string(dir.join("builder_test.py")).unwrap();
    let list = source.split("glyphs = \"\"\"").nth(1).and_then(|rest| rest.split("\"\"\"").next()).expect("the glyph list of makeTTFont");
    let names = list.split_whitespace().map(String::from).chain((800..=1001).map(|cid| format!("cid{cid:05}"))).collect();
    let order = GlyphOrder::new(names).unwrap();
    compare_with_dumps(FEALIB, &dir.join("data"), &order, 139);
}

#[test]
fn fea_rs_files_compile_to_the_tables_fea_rs_expects() {
    let Some(dir) = suite(FEA_RS) else { return };
    compare_with_dumps(FEA_RS, &dir.join("good"), &mini_latin_order(&dir), 85);
}

/// The lines of the errors in one of fea-rs's `.ERR` files, whose places read
/// `in <path> at <line>:<column>`.
fn expected_error_lines(text: &str) -> BTreeSet<usize> {
    text.lines().filter_map(|l| l.strip_prefix("in ")?.rsplit_once(" at ")?.1.split_once(':')?.0.parse().ok()).collect()
}

#[test]
fn invalid_fea_rs_files_fail_at_the_lines_fea_rs_names() {
    let Some(dir) = suite(FEA_RS) else { return };
    let (order, axes) = (mini_latin_order(&dir), axes());
    let dir = dir.join("bad");
    let stems = stems(&dir, "ERR");
    assert!(stems.len() >= 63, "only {} invalid files", stems.len());
    let mut found = Vec::new();
    for stem in &stems {
        let messages = guarded(|| {
            let want = expected_error_lines(&std::fs::read_to_string(dir.join(format!("{stem}.ERR"))).unwrap());
            assert!(!want.is_empty(), "{stem}.ERR names no line");
            let Err(diagnostics) = compile(&dir, stem, &order, &axes) else {
                return vec![format!("compiles; expected errors at lines {want:?}")];
            };
            let text = std::fs::read(dir.join(format!("{stem}.fea"))).unwrap();
            let line = |d: &Diagnostic| 1 + text.iter().take(d.span.start).filter(|b| **b == b'\n').count();
            // A message without a file is about the whole request and stands at no line.
            let got: Vec<(Option<usize>, &str)> =
                diagnostics.iter().filter(|d| d.is_error()).map(|d| ((!d.file.is_empty()).then(|| line(d)), d.message.as_str())).collect();
            let missing: Vec<&usize> = want.iter().filter(|w| !got.iter().any(|(l, _)| *l == Some(**w))).collect();
            if missing.is_empty() { Vec::new() } else { vec![format!("no error at lines {missing:?}; found {got:?}")] }
        });
        found.extend(messages.into_iter().map(|m| (stem.clone(), m)));
    }
    report("fea-rs, invalid files", stems.len(), &found);
}
