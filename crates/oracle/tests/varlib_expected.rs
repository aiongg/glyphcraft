//! The designspaces of fontTools' `varLib` tests, built and compared with the tables those tests
//! expect (P12.tests.12). No reference tool runs: the expected tables are files of the suite.
//!
//! Two ways lead to a variable font, and a case names the one it takes:
//!
//! - `merged`: `font.mergeMasters` on the designspace and the suite's compiled masters (`.ttx`),
//!   the way the suite itself builds them. Every table a test of the suite looks at is compared.
//! - `compiled`: the designspace opened with its UFO masters and compiled. The suite holds UFOs
//!   for some families only. Their outlines were converted to TrueType apart from the compiled
//!   masters, so a few glyphs differ in the data itself ([`Source::drift`]). fontmake's builds of
//!   these UFOs differ from the expected fonts in those glyphs and nowhere else in what a case
//!   compares.
//!
//! A table is compared as its XML dump, after the expected text was imported and dumped by the
//! same code. Where the dumps differ, the tables that hold deltas or feature variations are
//! compared by value at a grid of locations, as their encoding is free. Everything that differs is listed in
//! one failure, by case; a difference that is a choice of ours has a row in [`ACCEPTED`].
//!
//! The cases, and how each is built, come from fontTools `Tests/varLib/varLib_test.py` and
//! `reversed_axis_test.py` (commit 9d3adb44, MIT License, Copyright (c) 2017 Just van Rossum and the
//! fontTools authors). Their files are read from `corpus/`; without it the test is skipped.
//! Discrete axes, axis subsets and axis maps have tests of their own in `io-ufo` and `interp`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use glyphcraft_compile::var::{VarFlavour, VariableOptions, compile_variable};
use glyphcraft_compile::{Compiled, Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_engine::io::open;
use glyphcraft_oracle::outline::{self, Match};
use glyphcraft_oracle::variable::{MAX_LOCATIONS, Space, compare_variable};
use glyphcraft_oracle::{DEFAULT_TIMESTAMP, evaluate};
use glyphcraft_tables::ttx::{self, DumpOptions, Element, ImportOptions};
use glyphcraft_tables::{Flavour as SfntFlavour, SfntFont, Tag, WriteOptions};
use serde_json::json;
use skrifa::instance::{Location, LocationRef, Size};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::layout::Condition;
use skrifa::raw::types::GlyphId;
use skrifa::{FontRef, MetadataProvider};

/// The differences that are meant: the case, a part of the message, why. A row that covers
/// nothing fails the test, so that the list stays true.
const ACCEPTED: &[(&str, &str, &str)] = &[
    ("merged Build", "missing nameID=257 platformID=0", PERSIAN),
    ("merged Build", "ltag: missing", PERSIAN),
    ("compiled Build", "missing nameID=257 platformID=0", PERSIAN),
    (
        "merged SingleMaster",
        "no axis with a range",
        "font.mergeMasters needs an axis to vary on and two masters; a static compile of the source builds the font",
    ),
    ("merged TestBASE", "'BASE' tables that differ", "font.mergeMasters does not merge BASE and says so (excludeTables builds the rest)"),
    ("merged TestVariableCOLR", "'COLR' tables that differ", "font.mergeMasters does not merge COLR version 1 and says so"),
    ("merged TestCFF2Input", "CFF2 masters", "font.mergeMasters takes CFF masters, not CFF2 ones, and says so"),
    ("merged TestSparseCFF2VF", "CID-keyed", "font.mergeMasters does not take CID-keyed masters and says so"),
    (
        "compiled SingleMaster",
        "needs two masters and an axis with a range",
        "a source that cannot vary is refused as a variable font; varLib writes an axis of one value, fontc a static font",
    ),
    (
        "compiled BuildGvarCompositeExplicitDelta",
        "phantom: uni0308 phantom advance",
        "a UFO glyphsLib wrote keeps a non-spacing mark's drawn width in its originalWidth lib key, and that width is compiled (docs/spec/40-compile.md)",
    ),
    ("merged Build", STAT_VERSIONS, STAT_1_2),
    ("merged SparseMasters", STAT_VERSIONS, STAT_1_2),
    ("merged DropOnCurves", STAT_VERSIONS, STAT_1_2),
    ("compiled Build", STAT_VERSIONS, STAT_1_2),
    ("compiled SparseMasters_ufo", STAT_VERSIONS, STAT_1_2),
];
const STAT_VERSIONS: &str = r#"STAT/Version: expected value="0x00010001", found value="0x00010002""#;
const STAT_1_2: &str = "STAT is version 1.2, as fontc writes it; varLib writes 1.1, and only axis value format 4 tells them apart";
const PERSIAN: &str = "a language without a Windows id is left out with a warning; fontTools writes it with an ltag table";

/// The compiled masters of the designspaces that name UFOs of `master_ufo`.
const TTF: &str = "{dirname}/../master_ttx_interpolatable_ttf/{stem}.ttx";
/// The compiled masters beside the UFOs the designspace names, or named by it themselves.
const HERE: &str = "{dirname}/{stem}.ttx";

/// Every table the suite's whole-font dumps hold but `head`, which it leaves out, and `loca`,
/// which has no content of its own.
const WHOLE: &[Tag] = &[
    *b"hhea", *b"maxp", *b"OS/2", *b"hmtx", *b"cmap", *b"fpgm", *b"cvt ", *b"glyf", *b"name", *b"post", *b"GDEF", *b"GPOS", *b"GSUB", *b"HVAR",
    *b"MVAR", *b"STAT", *b"cvar", *b"fvar", *b"gvar", *b"ltag",
];

/// Values on either side of each bound of the `FeatureVars` rules.
const RULE_BOUNDS: &[(&str, f64)] =
    &[("wght", 199.0), ("wght", 201.0), ("wght", 499.0), ("wght", 501.0), ("cntr", 24.0), ("cntr", 26.0), ("cntr", 74.0), ("cntr", 76.0)];

/// A designspace merged from its compiled masters.
struct Merge {
    name: &'static str,
    finder: &'static str,
    /// The dump in `test_results`.
    expected: &'static str,
    tables: &'static [Tag],
}

const fn merge(name: &'static str, finder: &'static str, expected: &'static str, tables: &'static [Tag]) -> Merge {
    Merge { name, finder, expected, tables }
}

const MERGES: &[Merge] = &[
    merge("Build", TTF, "BuildMain", WHOLE),
    merge("BuildReuseNameId2", TTF, "BuildReuseNameId2", const { &[*b"fvar"] }),
    merge("BuildAvarSingleAxis", TTF, "BuildAvarSingleAxis", const { &[*b"avar"] }),
    merge("BuildAvarIdentityMaps", TTF, "BuildAvarIdentityMaps", const { &[*b"avar"] }),
    merge("BuildAvarEmptyAxis", TTF, "BuildAvarEmptyAxis", const { &[*b"avar"] }),
    merge("BuildAvar2", TTF, "BuildAvar2", const { &[*b"avar"] }),
    merge("BuildGvarCompositeExplicitDelta", TTF, "BuildGvarCompositeExplicitDelta", const { &[*b"gvar"] }),
    merge("FeatureVars", TTF, "FeatureVars", const { &[*b"fvar", *b"GSUB"] }),
    merge("FeatureVarsCustomTag", TTF, "FeatureVarsCustomTag", const { &[*b"fvar", *b"GSUB"] }),
    merge("FeatureVarsWholeRange", TTF, "FeatureVarsWholeRange", const { &[*b"fvar", *b"GSUB"] }),
    merge("FeatureVarsWholeRangeEmpty", TTF, "FeatureVarsWholeRange", const { &[*b"fvar", *b"GSUB"] }),
    merge("SingleMaster", TTF, "SingleMaster", const { &[*b"GDEF", *b"HVAR", *b"MVAR", *b"STAT", *b"fvar", *b"cvar", *b"gvar", *b"name"] }),
    merge("SparseMasters", HERE, "SparseMasters", WHOLE),
    merge("InconsistentUseMyMetrics", HERE, "InconsistentUseMyMetrics-VF", const { &[*b"hmtx", *b"glyf", *b"fvar", *b"HVAR"] }),
    merge("DropOnCurves", "{dirname}/../master_ttx_drop_oncurves/{stem}.ttx", "DropOnCurves", WHOLE),
    merge("TestCFF2", HERE, "BuildTestCFF2", const { &[*b"fvar", *b"CFF2"] }),
    merge("TestCFF2Input", HERE, "BuildTestCFF2", const { &[*b"fvar", *b"CFF2"] }),
    merge("TestNonMarkingCFF2", HERE, "TestNonMarkingCFF2", const { &[*b"CFF2"] }),
    merge("TestSparseCFF2VF", HERE, "TestSparseCFF2VF", const { &[*b"fvar", *b"CFF2"] }),
    merge("SparseCFF2", HERE, "SparseCFF2-VF", const { &[*b"CFF2", *b"fvar", *b"hmtx", *b"HVAR"] }),
    merge("TestVVAR", HERE, "TestVVAR", const { &[*b"VVAR"] }),
    merge("test_vpal", HERE, "test_vpal", const { &[*b"GPOS"] }),
    merge("TestBASE", HERE, "TestBASE", const { &[*b"BASE"] }),
    merge("TestVariableCOLR", HERE, "TestVariableCOLR-VF", const { &[*b"fvar", *b"glyf", *b"COLR", *b"CPAL"] }),
];

/// Designspaces the suite refuses too, with a part of our message.
const REFUSED: &[(&str, &str)] =
    &[("IncompatibleFeatures", "'GPOS'"), ("IncompatibleArrays", "'GPOS'"), ("IncompatibleLookupTypes", "'GPOS'"), ("InterpolateLayout3", "ax")];

/// A designspace compiled from its UFOs.
struct Source {
    name: &'static str,
    expected: &'static str,
    /// The compiled master at the default location, which gives the expected font the tables the
    /// dump leaves out.
    base: &'static str,
    /// The tables compared as dumps.
    dumps: &'static [Tag],
    /// The checks of the variable comparison (`glyphcraft_oracle::variable::CHECKS`).
    checks: &'static [&'static str],
    /// Glyphs whose outlines in the UFOs are not those of the compiled masters.
    drift: &'static [&'static str],
}

/// The curves of `TestFamily` were split at other points.
const CURVED: &[&str] = &["a", "dollar", "dollar.nostroke"];

const SOURCES: &[Source] = &[
    Source {
        name: "Build",
        expected: "BuildMain",
        base: "TestFamily-Master1",
        dumps: &[*b"fvar", *b"STAT"],
        checks: &["outlines", "advances", "phantom", "MVAR"],
        drift: CURVED,
    },
    Source { name: "BuildReuseNameId2", expected: "BuildReuseNameId2", base: "TestFamily-Master1", dumps: &[*b"fvar"], checks: &[], drift: &[] },
    avar("BuildAvarSingleAxis"),
    avar("BuildAvarIdentityMaps"),
    avar("BuildAvarEmptyAxis"),
    avar("BuildAvar2"),
    // The UFOs have no `.notdef`: the compiler draws one.
    Source {
        name: "BuildGvarCompositeExplicitDelta",
        expected: "BuildGvarCompositeExplicitDelta",
        base: "TestFamily4-Regular",
        dumps: &[],
        checks: &["outlines", "phantom"],
        drift: &[".notdef"],
    },
    rules("FeatureVars", "FeatureVars"),
    rules("FeatureVarsCustomTag", "FeatureVarsCustomTag"),
    rules("FeatureVarsWholeRange", "FeatureVarsWholeRange"),
    rules("FeatureVarsWholeRangeEmpty", "FeatureVarsWholeRange"),
    Source {
        name: "SingleMaster",
        expected: "SingleMaster",
        base: "TestFamily-Master0",
        dumps: &[*b"fvar", *b"STAT"],
        checks: &["outlines", "advances", "MVAR"],
        drift: CURVED,
    },
    // The underline of the UFOs does not vary, so MVAR is not compared.
    Source {
        name: "SparseMasters_ufo",
        expected: "SparseMasters",
        base: "SparseMasters-Regular",
        dumps: &[*b"fvar", *b"STAT"],
        checks: &["outlines", "advances", "phantom"],
        drift: &[],
    },
];

const fn avar(name: &'static str) -> Source {
    Source { name, expected: name, base: "TestFamily3-Regular", dumps: const { &[*b"avar"] }, checks: &[], drift: &[] }
}

const fn rules(name: &'static str, expected: &'static str) -> Source {
    Source { name, expected, base: "TestFamily-Master1", dumps: const { &[*b"fvar"] }, checks: &["GSUB variations"], drift: &[] }
}

// ── Files ──────────────────────────────────────────────────────────────────────────────────────

fn data() -> Option<PathBuf> {
    let corpus = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let dir = corpus.join("fonttools/Tests/varLib/data");
    if dir.is_dir() {
        // The master pattern folds `..` by spelling, which a link in the path would mislead.
        return Some(dir.canonicalize().unwrap());
    }
    eprintln!("{} absent: skipped (cargo xtask corpus --fetch)", dir.display());
    None
}

/// An empty folder of this run.
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-varlib-{}-{}", name.replace([' ', '.'], "-"), std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn read_text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            // Not `copy`, which would copy a read-only mode too.
            std::fs::write(&target, std::fs::read(entry.path()).unwrap()).unwrap();
        }
    }
}

/// `TestFamily`'s compiled masters, and the rules of its designspaces, call its glyphs by code
/// point; its UFOs call them by name. This gives `text` the names of the UFOs.
fn source_names(text: &str) -> String {
    text.replace("uni0020", "space").replace("uni0024", "dollar").replace("uni0041", "A").replace("uni0061", "a")
}

// ── The two builds ─────────────────────────────────────────────────────────────────────────────

fn merged(input: &Path, name: &str, finder: &str) -> Result<SfntFont, String> {
    let out = temp(&format!("merged-{name}"));
    let params = json!({
        "input": input,
        "masterFinder": finder,
        "outputDir": out,
        "timestamp": "keep",
        "dropImpliedOncurves": name == "DropOnCurves",
    });
    let made = Session::new().execute("font.mergeMasters", &params).map_err(|e| format!("refused: {e}"))?;
    let path = made["fonts"][0]["files"][0]["path"].as_str().ok_or("the result names no file")?.to_string();
    let font = glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).map_err(|e| e.to_string());
    let _ = std::fs::remove_dir_all(&out);
    font
}

fn options() -> Options {
    Options { timestamp: DEFAULT_TIMESTAMP, remove_overlap: false, ..Options::default() }
}

/// The variable font of the designspace at `path`, compiled from its UFOs.
fn compiled_at(path: &Path, flavour: VarFlavour) -> Result<Compiled, String> {
    let (font, _) = open(path, None).map_err(|e| format!("not read: {e}"))?;
    let var = VariableOptions { flavour, ..VariableOptions::default() };
    compile_variable(&font, None, &options(), &var).map(|v| v.compiled).map_err(|e| format!("refused: {e}"))
}

/// The variable font of a designspace of the suite, its rules given the glyph names of the UFOs.
fn compiled(data: &Path, name: &str, flavour: VarFlavour) -> Result<Compiled, String> {
    let file = format!("{name}.designspace");
    let text = read_text(&data.join(&file));
    let renamed = source_names(&text);
    if renamed == text {
        return compiled_at(&data.join(file), flavour);
    }
    let dir = temp(&format!("compiled-{name}"));
    copy_folder(&data.join("master_ufo"), &dir.join("master_ufo"));
    std::fs::write(dir.join(&file), renamed).unwrap();
    let made = compiled_at(&dir.join(file), flavour);
    let _ = std::fs::remove_dir_all(&dir);
    made
}

// ── Comparing ──────────────────────────────────────────────────────────────────────────────────

/// One table of `font` as an element tree.
fn tree(font: &SfntFont, tag: Tag) -> Result<Element, String> {
    let text = ttx::dump(font, &DumpOptions { tables: vec![tag], strict: true, ..DumpOptions::default() }).map_err(|e| e.to_string())?;
    let root = ttx::parse(&text).map_err(|e| e.to_string())?;
    root.child(&ttx::tag_to_xml(tag)).cloned().ok_or_else(|| "the dump lacks the table".to_string())
}

fn attributes(e: &Element) -> String {
    e.attributes.iter().map(|(k, v)| format!("{k}={v:?}")).collect::<Vec<_>>().join(" ")
}

/// Where `got` first differs from `want`, as a path of element names.
fn first_difference(want: &Element, got: &Element, above: &str) -> Option<String> {
    let index = want.attribute("index").or(want.attribute("glyph")).map(|i| format!("[{i}]")).unwrap_or_default();
    let path = format!("{above}{}{index}", want.name);
    if want.name != got.name {
        return Some(format!("{path}: found {} {}", got.name, attributes(got)));
    }
    if want.attributes != got.attributes {
        return Some(format!("{path}: expected {}, found {}", attributes(want), attributes(got)));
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

/// The name records from id `first` up, by their four ids.
fn names(table: &Element, first: u16) -> BTreeMap<String, String> {
    let key = |r: &Element| ["nameID", "platformID", "platEncID", "langID"].map(|k| format!("{k}={}", r.attribute(k).unwrap_or("?"))).join(" ");
    let id = |r: &Element| r.attribute("nameID").and_then(|v| v.parse::<u16>().ok());
    table.children.iter().filter(|r| id(r).is_some_and(|id| id >= first)).map(|r| (key(r), r.text.trim().to_string())).collect()
}

/// What differs between two sets of name records, one line each.
fn name_differences(want: &BTreeMap<String, String>, got: &BTreeMap<String, String>) -> Vec<String> {
    let keys: BTreeSet<&String> = want.keys().chain(got.keys()).collect();
    keys.into_iter()
        .filter_map(|k| match (want.get(k), got.get(k)) {
            (Some(w), Some(g)) if w == g => None,
            (Some(w), Some(g)) => Some(format!("name: {k}: expected {w:?}, found {g:?}")),
            (Some(w), None) => Some(format!("name: missing {k} {w:?}")),
            (None, g) => Some(format!("name: not expected {k} {:?}", g.map(String::as_str).unwrap_or_default())),
        })
        .collect()
}

fn bytes_of(font: &SfntFont) -> Vec<u8> {
    glyphcraft_tables::write(font, &WriteOptions::default()).unwrap()
}

/// Every combination of each axis's ends, default and the values halfway, with the values of
/// `extra` on the axes they name.
fn grid(font: &FontRef, extra: &[(&str, f64)]) -> Space {
    let mut space = Space::of_font(font);
    let mut places: Vec<Vec<f64>> = vec![Vec::new()];
    for axis in &space.axes {
        let (min, default, max) = (axis.minimum, axis.default, axis.maximum);
        let mut values = vec![min, (min + default) / 2.0, default, (default + max) / 2.0, max];
        values.extend(extra.iter().filter(|(tag, _)| *tag == axis.tag).map(|(_, v)| *v));
        values.sort_by(f64::total_cmp);
        values.dedup();
        places = places
            .iter()
            .flat_map(|place| {
                values.iter().map(move |v| {
                    let mut at = place.clone();
                    at.push(*v);
                    at
                })
            })
            .collect();
    }
    assert!(places.len() <= MAX_LOCATIONS, "{} locations", places.len());
    space.masters = places.into_iter().map(|p| (String::new(), p)).collect();
    space
}

/// What `checks` find between two variable fonts on the grid, outlines of `drift` left out.
fn value_differences(ours: &SfntFont, expected: &SfntFont, checks: &[&str], drift: &[&str]) -> Vec<String> {
    let (ours, expected) = (bytes_of(ours), bytes_of(expected));
    let space = grid(&FontRef::new(&expected).unwrap(), if checks.contains(&"GSUB variations") { RULE_BOUNDS } else { &[] });
    let compared = match compare_variable(&ours, &expected, Some(&space)) {
        Ok(c) => c,
        Err(e) => return vec![e],
    };
    let left_out = |key: &str| drift.iter().any(|g| key.starts_with(&format!("{g} outline at ")));
    let mut out: Vec<String> = compared.source_reading.iter().map(|f| f.message.clone()).collect();
    for table in compared.tables.iter().filter(|t| checks.contains(&t.tag.as_str())) {
        let found: Vec<_> = table.differences.iter().filter(|d| !left_out(&d.key)).collect();
        if let Some(d) = found.first() {
            out.push(format!("{}: {}: expected {}, found {} ({} such differences)", table.tag, d.key, d.theirs, d.ours, found.len()));
        }
    }
    out
}

/// The vertical origins `VVAR` moves otherwise in one font than in the other.
fn origin_differences(ours: &SfntFont, expected: &SfntFont) -> Vec<String> {
    let (ours, expected) = (bytes_of(ours), bytes_of(expected));
    let (a, b) = (FontRef::new(&ours).unwrap(), FontRef::new(&expected).unwrap());
    let count = b.maxp().unwrap().num_glyphs();
    let mut out = Vec::new();
    for (_, place) in grid(&b, &[]).masters {
        let delta = |font: &FontRef, glyph: u16| {
            let settings = font.axes().iter().zip(&place).map(|(axis, v)| (axis.tag(), *v as f32)).collect::<Vec<_>>();
            let location = font.axes().location(settings);
            font.vvar().ok().and_then(|v| v.v_origin_y_delta(GlyphId::new(glyph.into()), location.coords())).map_or(0.0, |d| d.to_f64())
        };
        out.extend((0..count).filter_map(|g| {
            let (x, y) = (delta(&a, g), delta(&b, g));
            ((x - y).abs() > 0.5).then(|| format!("VVAR: origin of glyph {g} at {place:?}: expected {y}, found {x}"))
        }));
    }
    out
}

/// The differences by value of a table whose dump differs; `None` for a table without a
/// comparison by value.
fn by_value(tag: Tag, ours: &SfntFont, expected: &SfntFont) -> Option<Vec<String>> {
    let checks: &[&str] = match &tag {
        b"gvar" | b"glyf" | b"CFF2" => &["outlines", "phantom"],
        b"HVAR" => &["advances"],
        b"MVAR" => &["MVAR"],
        b"GSUB" => &["GSUB variations"],
        b"VVAR" => &["vertical advances"],
        _ => return None,
    };
    let mut out = value_differences(ours, expected, checks, &[]);
    if &tag == b"VVAR" {
        out.extend(origin_differences(ours, expected));
    }
    if &tag == b"GSUB" {
        // What the features are and which languages have them is not free.
        let parts = |font: &SfntFont| tree(font, tag).map(|t| (t.child("ScriptList").cloned(), t.child("FeatureList").cloned()));
        if parts(ours) != parts(expected) {
            out.push("GSUB: the scripts or features differ".into());
        }
    }
    Some(out)
}

/// `font` with the tables of `tables` as `text` gives them, and without those it lacks.
fn with_expected(font: &SfntFont, text: &str, tables: &[Tag]) -> Result<SfntFont, String> {
    let root = ttx::parse(text).map_err(|e| format!("the expected dump cannot be read: {e}"))?;
    let (given, lacking): (Vec<Tag>, Vec<Tag>) = tables.iter().partition(|t| root.child(&ttx::tag_to_xml(**t)).is_some());
    assert!(!given.is_empty(), "the expected dump holds none of the tables");
    let mut font = font.clone();
    for tag in lacking {
        font.remove(tag);
    }
    ttx::import(font, text, &ImportOptions { tables: given, keep_bounds: true }).map_err(|e| format!("the expected dump cannot be imported: {e}"))
}

/// What tells the versions of two tables apart; `got` is given the version of `want`, so that the rest compares.
fn version_difference(want: &Element, got: &mut Element) -> Option<String> {
    let want_version = want.child("Version")?;
    let version = got.children.iter_mut().find(|c| c.name == "Version")?;
    let found = first_difference(want_version, version, &format!("{}/", want.name))?;
    version.attributes.clone_from(&want_version.attributes);
    Some(found)
}

/// Everything in which `tables` of `ours` differ from those of `expected`.
fn table_differences(ours: &SfntFont, expected: &SfntFont, tables: &[Tag]) -> Vec<String> {
    let mut out = Vec::new();
    for &tag in tables {
        let name = ttx::tag_to_xml(tag);
        let found = match (expected.get(tag).is_some(), ours.get(tag).is_some()) {
            (false, false) => continue,
            (true, false) => format!("{name}: missing"),
            (false, true) => format!("{name}: not expected"),
            (true, true) => match (tree(expected, tag), tree(ours, tag)) {
                (Ok(want), Ok(got)) if &tag == b"name" => {
                    out.extend(name_differences(&names(&want, 0), &names(&got, 0)));
                    continue;
                }
                (Ok(want), Ok(mut got)) => {
                    if &tag == b"STAT" {
                        out.extend(version_difference(&want, &mut got));
                    }
                    match first_difference(&want, &got, "") {
                        Some(difference) => difference,
                        None => continue,
                    }
                }
                (Err(e), _) => format!("{name}: the expected table cannot be dumped: {e}"),
                (_, Err(e)) => format!("{name}: cannot be dumped: {e}"),
            },
        };
        match by_value(tag, ours, expected) {
            Some(values) if values.is_empty() => {}
            Some(values) => out.push(format!("{found}; by value: {}", values.join("; "))),
            None => out.push(found),
        }
    }
    out
}

// ── The cases ──────────────────────────────────────────────────────────────────────────────────

fn check_merge(data: &Path, case: &Merge) -> Vec<String> {
    let ours = match merged(&data.join(format!("{}.designspace", case.name)), case.name, case.finder) {
        Ok(font) => font,
        Err(e) => return vec![e],
    };
    let text = read_text(&data.join(format!("test_results/{}.ttx", case.expected)));
    match with_expected(&ours, &text, case.tables) {
        Ok(expected) => table_differences(&ours, &expected, case.tables),
        Err(e) => vec![e],
    }
}

fn check_source(data: &Path, case: &Source) -> Vec<String> {
    let ours = match compiled(data, case.name, VarFlavour::TrueType) {
        Ok(made) => glyphcraft_tables::read(&made.bytes, 0).unwrap(),
        Err(e) => return vec![e],
    };
    let import = |font: SfntFont, text: &str| ttx::import(font, text, &ImportOptions::default()).unwrap();
    let base = source_names(&read_text(&data.join(format!("master_ttx_interpolatable_ttf/{}.ttx", case.base))));
    let mut base = import(SfntFont::new(SfntFlavour::TrueType), &base);
    let text = source_names(&read_text(&data.join(format!("test_results/{}.ttx", case.expected))));
    let root = ttx::parse(&text).unwrap();
    // The axes, and the names that ids refer to, are ours where the dump leaves them out.
    for tag in [*b"fvar", *b"name"] {
        if let (None, Some(table)) = (root.child(&ttx::tag_to_xml(tag)), ours.get(tag)) {
            base.insert(tag, table.to_vec());
        }
    }
    let given: Vec<Tag> = WHOLE.iter().chain(&[*b"avar"]).copied().filter(|t| root.child(&ttx::tag_to_xml(*t)).is_some()).collect();
    let expected = match with_expected(&base, &text, &given) {
        Ok(font) => font,
        Err(e) => return vec![e],
    };
    let mut out = table_differences(&ours, &expected, case.dumps);
    if case.name == "Build" {
        // The names of the axes and instances; the others are the masters' own business.
        let own = |font: &SfntFont| names(&tree(font, *b"name").unwrap(), 256);
        out.extend(name_differences(&own(&expected), &own(&ours)));
    }
    if !case.checks.is_empty() {
        out.extend(value_differences(&ours, &expected, case.checks, case.drift));
    }
    out
}

/// `KerningMerging`: the kerning in effect at each master, as `test_kerning_merging` states it.
/// Classes differ between the masters, and glyphs of no class get no value.
fn check_kerning(data: &Path) -> Vec<String> {
    let font = match merged(&data.join("KerningMerging.designspace"), "KerningMerging", HERE) {
        Ok(font) => bytes_of(&font),
        Err(e) => return vec![e],
    };
    let font = FontRef::new(&font).unwrap();
    let glyph_names: HashMap<u32, String> = skrifa::GlyphNames::new(&font).iter().map(|(g, n)| (g.to_u32(), n.to_string())).collect();
    let expected: [(f32, &[(&str, f64)]); 3] =
        [(400.0, &[("A B", -20.0), ("A D", -20.0)]), (100.0, &[("A C", 10.0), ("B C", 10.0)]), (900.0, &[("A D", 40.0), ("B D", 40.0)])];
    let mut out = Vec::new();
    for (weight, pairs) in expected {
        let location = font.axes().location([("wght", weight)]);
        let (found, _) = evaluate::kerning(&font, location.coords(), &glyph_names);
        let found: BTreeMap<String, [f64; 4]> = found.into_iter().filter(|(_, v)| v.iter().any(|x| x.abs() > 0.01)).collect();
        // The advance is the third value of a record.
        let want: BTreeMap<String, [f64; 4]> = pairs.iter().map(|(pair, x)| (pair.to_string(), [0.0, 0.0, *x, 0.0])).collect();
        let same = found.len() == want.len()
            && want.iter().all(|(pair, w)| found.get(pair).is_some_and(|f| w.iter().zip(f).all(|(a, b)| (a - b).abs() <= 0.01)));
        if !same {
            out.push(format!("kerning at {weight}: expected {want:?}, found {found:?}"));
        }
    }
    out
}

/// `TestNoOverwriteSTAT`: a `STAT` table of the default master stays.
fn check_kept_stat(data: &Path) -> Vec<String> {
    let ours = match merged(&data.join("TestNoOverwriteSTAT.designspace"), "TestNoOverwriteSTAT", HERE) {
        Ok(font) => font,
        Err(e) => return vec![e],
    };
    let text = read_text(&data.join("master_no_overwrite_stat/Test-CondensedThin.ttx"));
    match with_expected(&ours, &text, &[*b"STAT"]) {
        Ok(expected) => table_differences(&ours, &expected, &[*b"STAT"]),
        Err(e) => vec![e],
    }
}

/// `opsz` from 0 to 100, default 50, whose design values rise or fall.
fn optical_axis(falls: bool) -> (&'static str, [i32; 3]) {
    if falls {
        let map = r#"<map input="0" output="100"/><map input="25" output="80"/><map input="50" output="40"/><map input="75" output="10"/><map input="100" output="0"/>"#;
        (map, [100, 40, 0])
    } else {
        let map = r#"<map input="0" output="0"/><map input="25" output="10"/><map input="50" output="40"/><map input="75" output="80"/><map input="100" output="100"/>"#;
        (map, [0, 40, 100])
    }
}

/// The range of the first feature variation record of a designspace with one rule on
/// [`optical_axis`], as `test_feature_variation_bounds_follow_design_axis_direction` builds it.
fn rule_range(data: &Path, name: &str, merges: bool, falls: bool, bounds: &str) -> Result<(f32, f32), String> {
    let (map, at) = optical_axis(falls);
    let (from, to) = if merges { ("uni0061", "uni0041") } else { ("a", "A") };
    let sources: String = at
        .iter()
        .enumerate()
        .map(|(i, v)| {
            format!(
                r#"<source filename="master_ufo/TestFamily-Master{i}.ufo" name="master_{i}"><location><dimension name="Size" xvalue="{v}"/></location></source>"#
            )
        })
        .collect();
    let text = format!(
        r#"<?xml version='1.0' encoding='utf-8'?>
<designspace format="4.1"><axes><axis tag="opsz" name="Size" minimum="0" default="50" maximum="100">{map}</axis></axes>
<rules><rule name="switch"><conditionset><condition name="Size" {bounds}/></conditionset><sub name="{from}" with="{to}"/></rule></rules>
<sources>{sources}</sources></designspace>
"#
    );
    let dir = temp(name);
    let path = dir.join("Rule.designspace");
    std::fs::write(&path, text).unwrap();
    let made = if merges {
        let finder = format!("{}/master_ttx_interpolatable_ttf/{{stem}}.ttx", data.display());
        merged(&path, name, &finder).map(|f| bytes_of(&f))
    } else {
        for i in 0..at.len() {
            let ufo = format!("master_ufo/TestFamily-Master{i}.ufo");
            copy_folder(&data.join(&ufo), &dir.join(&ufo));
        }
        compiled_at(&path, VarFlavour::TrueType).map(|c| c.bytes)
    };
    let _ = std::fs::remove_dir_all(&dir);
    let made = made?;
    let font = FontRef::new(&made).unwrap();
    let gsub = font.gsub().map_err(|e| e.to_string())?;
    let variations = gsub.feature_variations().ok_or("no feature variations")?.map_err(|e| e.to_string())?;
    let records = variations.feature_variation_records();
    if records.len() != 1 {
        return Err(format!("{} feature variation records", records.len()));
    }
    let set = records[0].condition_set(variations.offset_data()).ok_or("the record has no conditions")?.map_err(|e| e.to_string())?;
    let conditions = set.conditions();
    let first = conditions.iter().next();
    match first {
        Some(Ok(Condition::Format1AxisRange(c))) => Ok((c.filter_range_min_value().to_f32(), c.filter_range_max_value().to_f32())),
        _ => Err("the first condition is no axis range".into()),
    }
}

/// The ranges of rules on an axis whose design values rise and on one whose values fall: closed,
/// open at either end, and with its bounds swapped, which is refused.
fn rule_cases(data: &Path, found: &mut Vec<(String, String)>) -> usize {
    const CLOSED: &str = r#"minimum="20" maximum="80""#;
    const BELOW: &str = r#"maximum="80""#;
    const ABOVE: &str = r#"minimum="20""#;
    const SWAPPED: &str = r#"minimum="80" maximum="20""#;
    let third = 2.0f32 / 3.0;
    // Name, whether the axis falls, the condition's bounds, and the normalized range expected.
    type Case = (&'static str, bool, &'static str, Option<(f32, f32)>);
    let cases: [Case; 8] = [
        ("falling closed", true, CLOSED, Some((-third, 0.5))),
        ("falling below", true, BELOW, Some((-third, 1.0))),
        ("falling above", true, ABOVE, Some((-1.0, 0.5))),
        ("falling swapped", true, SWAPPED, None),
        ("rising closed", false, CLOSED, Some((-0.5, third))),
        ("rising below", false, BELOW, Some((-1.0, third))),
        ("rising above", false, ABOVE, Some((-0.5, 1.0))),
        ("rising swapped", false, SWAPPED, None),
    ];
    for (name, falls, bounds, expected) in cases {
        for (way, merges) in [("merged", true), ("compiled", false)] {
            let case = format!("{way} rule {name}");
            let messages = guarded(|| match (rule_range(data, &case, merges, falls, bounds), expected) {
                (Ok(got), Some(want)) if (got.0 - want.0).abs() <= 1.0 / 16384.0 && (got.1 - want.1).abs() <= 1.0 / 16384.0 => Vec::new(),
                (Ok(got), Some(want)) => vec![format!("expected the range {want:?}, found {got:?}")],
                (Ok(got), None) => vec![format!("built with the range {got:?}; a minimum above the maximum should be refused")],
                (Err(e), Some(_)) => vec![e],
                (Err(e), None) if e.starts_with("refused") && e.contains("minimum") => Vec::new(),
                (Err(e), None) => vec![format!("refused for another reason: {e}")],
            });
            found.extend(messages.into_iter().map(|m| (case.clone(), m)));
        }
    }
    2 * cases.len()
}

/// The `CFF2` font of a designspace draws, at each source, every glyph the source's UFO has as a
/// `CFF` font of that UFO alone draws it. The suite has no expected `CFF2` for its UFOs; this also
/// covers a sparse source and the glyphs left out as [`Source::drift`].
fn check_cff2(data: &Path, name: &str, sources: &[(&str, &[(&str, f32)])]) -> Vec<String> {
    let variable = match compiled(data, name, VarFlavour::Cff2) {
        Ok(made) => made,
        Err(e) => return vec![e],
    };
    let var_font = FontRef::new(&variable.bytes).unwrap();
    let mut out = Vec::new();
    for (ufo, at) in sources {
        let (font, _) = open(&data.join(format!("master_ufo/{ufo}.ufo")), None).unwrap();
        let single = compile(&font, &font.default_target().unwrap(), Flavour::Cff, &options()).unwrap();
        let single_font = FontRef::new(&single.bytes).unwrap();
        let location: Location = var_font.axes().location(at.iter().copied());
        let (var_metrics, metrics) =
            (var_font.glyph_metrics(Size::unscaled(), &location), single_font.glyph_metrics(Size::unscaled(), LocationRef::default()));
        for (i, glyph) in single.glyph_order.iter().enumerate() {
            let place = format!("{glyph} at {ufo} {at:?}");
            let Some(k) = variable.glyph_order.iter().position(|n| n == glyph) else {
                out.push(format!("{place}: not in the variable font"));
                continue;
            };
            let id = |i: usize| GlyphId::new(u32::try_from(i).unwrap());
            let (ours, want) = (outline::draw_at(&var_font, id(k), (&location).into()), outline::draw(&single_font, id(i)));
            match (ours, want) {
                (Ok((a, _)), Ok(b)) => {
                    if let Match::Different { ours, theirs } = outline::compare(&a.unwrap_or_default(), &b.unwrap_or_default()) {
                        out.push(format!("{place}: expected {theirs}, found {ours}"));
                    }
                }
                (a, b) => out.push(format!("{place}: not drawn: {:?} {:?}", a.err(), b.err())),
            }
            let (a, b) = (var_metrics.advance_width(id(k)).unwrap_or(-1.0), metrics.advance_width(id(i)).unwrap_or(-1.0));
            if (a - b).abs() > 0.51 {
                out.push(format!("{place}: expected the advance {b}, found {a}"));
            }
        }
    }
    out
}

// ── The report ─────────────────────────────────────────────────────────────────────────────────

/// What `check` finds in one case; a panic counts as a finding, so that it hides no other case.
fn guarded(check: impl FnOnce() -> Vec<String>) -> Vec<String> {
    catch_unwind(AssertUnwindSafe(check)).unwrap_or_else(|_| vec!["panicked (message above)".into()])
}

#[test]
fn varlib_designspaces_give_the_tables_varlib_expects() {
    let Some(data) = data() else { return };
    let mut found: Vec<(String, String)> = Vec::new();
    let mut cases = 0usize;
    let mut run = |name: String, check: &dyn Fn() -> Vec<String>| {
        cases += 1;
        found.extend(guarded(check).into_iter().map(|m| (name.clone(), m)));
    };
    for case in MERGES {
        run(format!("merged {}", case.name), &|| check_merge(&data, case));
    }
    for (name, part) in REFUSED {
        run(format!("merged {name}"), &|| match merged(&data.join(format!("{name}.designspace")), name, HERE) {
            Ok(_) => vec!["built, and varLib refuses it".into()],
            Err(e) if e.contains(part) => Vec::new(),
            Err(e) => vec![format!("the message does not name {part}: {e}")],
        });
    }
    run("merged KerningMerging".into(), &|| check_kerning(&data));
    run("merged TestNoOverwriteSTAT".into(), &|| check_kept_stat(&data));
    for case in SOURCES {
        run(format!("compiled {}", case.name), &|| check_source(&data, case));
    }
    run("compiled Build as CFF2".into(), &|| {
        check_cff2(
            &data,
            "Build",
            &[
                ("TestFamily-Master0", &[("wght", 0.0), ("cntr", 0.0)]),
                ("TestFamily-Master1", &[("wght", 368.0), ("cntr", 0.0)]),
                ("TestFamily-Master2", &[("wght", 1000.0), ("cntr", 0.0)]),
                ("TestFamily-Master3", &[("wght", 1000.0), ("cntr", 100.0)]),
                ("TestFamily-Master0", &[("wght", 0.0), ("cntr", 100.0)]),
                ("TestFamily-Master4", &[("wght", 368.0), ("cntr", 100.0)]),
            ],
        )
    });
    run("compiled SparseMasters_ufo as CFF2".into(), &|| {
        check_cff2(
            &data,
            "SparseMasters_ufo",
            &[
                ("SparseMasters-Regular", &[("wght", 350.0)]),
                ("SparseMasters-Medium", &[("wght", 450.0)]),
                ("SparseMasters-Bold", &[("wght", 625.0)]),
            ],
        )
    });
    cases += rule_cases(&data, &mut found);

    let covers = |row: &(&str, &str, &str), case: &str, message: &str| row.0 == case && message.contains(row.1);
    let mut lines: Vec<String> =
        found.iter().filter(|(c, m)| !ACCEPTED.iter().any(|row| covers(row, c, m))).map(|(c, m)| format!("{c}: {m}")).collect();
    for row in ACCEPTED.iter().filter(|row| !found.iter().any(|(c, m)| covers(row, c, m))) {
        lines.push(format!("{}: the accepted difference `{}` ({}) no longer shows: take its row out of ACCEPTED", row.0, row.1, row.2));
    }
    let differing: BTreeSet<&String> = found.iter().map(|(c, _)| c).collect();
    eprintln!("varLib: {cases} cases, {} as expected, {} accepted or listed", cases - differing.len(), differing.len());
    assert!(lines.is_empty(), "varLib: {} findings in {cases} cases:\n{}", lines.len(), lines.join("\n"));
}
