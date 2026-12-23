//! The subsetter against the fixtures of fontTools' own subset tests (MIT, Copyright 2013
//! Google, Inc.; `Tests/subset/subset_test.py` and `Tests/subset/data` at commit
//! 9d3adb44ed3ce295dd2f3ef78a2d4acb8f567efd). The `.ttx` files are read from `corpus/fonttools`
//! and the tests that need them are skipped without it. The cases the reference builds in Python
//! are built here; their expected tables are what pyftsubset gave for the same fonts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path as FsPath, PathBuf};

use glyphcraft_compile::{Flavour as CompileFlavour, Options, compile};
use glyphcraft_model::Font;

use super::layout::DEFAULT_LAYOUT_FEATURES;
use super::{DEFAULT_DROP_TABLES, SubsetOptions, SubsetResult, subset};
use crate::sfnt::{Flavour, SfntFont, Tag, read};
use crate::ttx::{DumpOptions, ImportOptions, dump, import, without_comments};

/// fontTools' `Tests` folder in the corpus.
fn suite() -> Option<PathBuf> {
    let corpus = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let dir = corpus.join("fonttools/Tests");
    if dir.join("subset/data").is_dir() {
        return Some(dir);
    }
    eprintln!("skipped: no fontTools tests at {}", dir.display());
    None
}

/// The font a `.ttx` file describes, its bounds as the file gives them.
fn font_of(path: &FsPath) -> crate::Result<SfntFont> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    import(SfntFont::new(Flavour::TrueType), &text, &ImportOptions { keep_bounds: true, ..ImportOptions::default() })
}

fn open(root: &FsPath, name: &str) -> SfntFont {
    font_of(&root.join("subset/data").join(format!("{name}.ttx"))).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn run(font: &SfntFont, set: impl FnOnce(&mut SubsetOptions)) -> SubsetResult {
    let mut options = SubsetOptions::default();
    set(&mut options);
    subset(font, &options).unwrap()
}

/// The elements right under the root of a TTX text: name → lines. What changes with every save
/// (checksum and dates) is left out.
fn sections(text: &str) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in text.lines().map(str::trim_end) {
        if current.is_none()
            && let Some(rest) = line.strip_prefix("  <")
            && rest.starts_with(|c: char| c.is_ascii_alphanumeric())
        {
            current = Some(rest.split([' ', '>', '/']).next().unwrap_or_default().to_string());
        }
        let Some(name) = &current else { continue };
        if !["<checkSumAdjustment ", "<modified ", "<created "].iter().any(|t| line.trim_start().starts_with(t)) {
            out.entry(name.clone()).or_default().push(line.to_string());
        }
        if line == format!("  </{name}>") || (line.starts_with(&format!("  <{name}")) && line.ends_with("/>")) {
            current = None;
        }
    }
    out
}

fn dumped(font: &SfntFont) -> BTreeMap<String, Vec<String>> {
    sections(&dump(font, &DumpOptions::default()).unwrap())
}

/// Table `name` of `font` as TTX text.
fn table(font: &SfntFont, name: &str) -> String {
    dumped(font).get(name).map(|lines| lines.join("\n")).unwrap_or_else(|| panic!("no {name} table"))
}

/// The default layout features and `more`.
fn features(more: &[&str]) -> Option<Vec<String>> {
    Some(DEFAULT_LAYOUT_FEATURES.iter().chain(more).map(|t| t.to_string()).collect())
}

fn all_features() -> Option<Vec<String>> {
    Some(vec!["*".to_string()])
}

/// What to call a case, the input, the expected dump (empty: the input itself), the options.
type Case = (&'static str, &'static str, &'static str, fn(&mut SubsetOptions));

/// Every test of the suite that compares the subset with a `.ttx` file.
const CASES: [Case; 44] = [
    ("layout scripts", "layout_scripts", "expect_layout_scripts", |o| {
        o.all_glyphs = true;
        o.layout_features = all_features();
        o.layout_scripts = Some(["latn", "arab.URD", "arab.dflt"].map(String::from).to_vec());
    }),
    ("no .notdef outline, OTF", "TestOTF-Regular", "expect_no_notdef_outline_otf", |o| o.gids = vec![0]),
    ("no .notdef outline, CID", "TestCID-Regular", "expect_no_notdef_outline_cid", |o| o.gids = vec![0]),
    ("no .notdef outline, TTF", "TestTTF-Regular", "expect_no_notdef_outline_ttf", |o| o.gids = vec![0]),
    ("ankr", "TestANKR", "expect_ankr", |o| o.glyphs = vec!["one".into()]),
    ("bsln 0", "TestBSLN-0", "expect_bsln_0", |o| o.glyphs = vec!["one".into()]),
    ("bsln 0 from 1", "TestBSLN-1", "expect_bsln_0", |o| o.unicodes = vec![0x30, 0x31]),
    ("bsln 1", "TestBSLN-1", "expect_bsln_1", |o| o.unicodes = vec![0x30, 0x31, 0x2EA2]),
    ("bsln 2", "TestBSLN-2", "expect_bsln_2", |o| o.glyphs = vec!["one".into()]),
    ("bsln 2 from 3", "TestBSLN-3", "expect_bsln_2", |o| o.unicodes = vec![0x30]),
    ("bsln 3", "TestBSLN-3", "expect_bsln_3", |o| o.unicodes = vec![0x30, 0x31, 0x2EA2]),
    ("BASE", "TestBASE", "expect_BASE", |o| o.gids = vec![2, 3]),
    ("COLR 0", "TestCLR-Regular", "expect_keep_colr", |o| o.glyphs = vec!["smileface".into()]),
    ("gvar", "TestGVAR", "expect_keep_gvar", |o| o.unicodes = vec![0x2B, 0x2212]),
    ("gvar with .notdef", "TestGVAR", "expect_keep_gvar_notdef_outline", |o| {
        o.unicodes = vec![0x30];
        o.notdef_outline = true;
    }),
    ("lcar 0", "TestLCAR-0", "expect_lcar_0", |o| o.unicodes = vec![0xFB01]),
    ("lcar 1", "TestLCAR-1", "expect_lcar_1", |o| o.unicodes = vec![0xFB01]),
    ("MATH", "TestMATH-Regular", "expect_keep_math", |o| o.unicodes = vec![0x41, 0x28, 0x302, 0x1D400, 0x1D435]),
    ("MATH with constants only", "test_math_partial", "expect_math_partial", |o| o.text = "A".into()),
    // These two fonts have no `post` table: `A` is the name `cmap` gives the glyph.
    ("opbd 0", "TestOPBD-0", "expect_opbd_0", |o| o.glyphs = vec!["A".into()]),
    ("opbd 1", "TestOPBD-1", "expect_opbd_1", |o| o.glyphs = vec!["A".into()]),
    ("prop 0", "TestPROP", "expect_prop_0", |o| {
        o.unicodes = vec![0x30, 0x31, 0x32];
        o.notdef_glyph = false;
    }),
    ("prop 1", "TestPROP", "expect_prop_1", |o| {
        o.unicodes = vec![0x30, 0x31, 0x32];
        o.notdef_outline = true;
    }),
    ("sbix", "sbix", "expect_sbix", |o| o.gids = vec![0, 1]),
    ("no hinting, CFF", "Lobster.subset", "expect_no_hinting_CFF", |o| {
        o.all_glyphs = true;
        o.hinting = false;
        o.notdef_outline = true;
    }),
    ("desubroutinize", "Lobster.subset", "expect_desubroutinize_CFF", |o| {
        o.all_glyphs = true;
        o.desubroutinize = true;
        o.notdef_outline = true;
    }),
    ("desubroutinize hinted subroutines", "test_hinted_subrs_CFF", "test_hinted_subrs_CFF.desub", |o| {
        o.all_glyphs = true;
        o.desubroutinize = true;
        o.notdef_outline = true;
    }),
    ("desubroutinize counter masks", "test_cntrmask_CFF", "test_cntrmask_CFF.desub", |o| {
        o.all_glyphs = true;
        o.desubroutinize = true;
        o.notdef_outline = true;
    }),
    ("no hinting, desubroutinize", "test_hinted_subrs_CFF", "expect_no_hinting_desubroutinize_CFF", |o| {
        o.all_glyphs = true;
        o.hinting = false;
        o.desubroutinize = true;
        o.notdef_outline = true;
    }),
    ("no hinting, TTF", "TestTTF-Regular", "expect_no_hinting_TTF", |o| {
        o.all_glyphs = true;
        o.hinting = false;
        o.notdef_outline = true;
    }),
    (".notdef width, CID", "NotdefWidthCID-Regular", "expect_notdef_width_cid", |o| o.gids = vec![0, 1]),
    ("HVAR and VVAR", "TestHVVAR", "expect_HVVAR", |o| o.text = "BD".into()),
    ("HVAR and VVAR, glyph ids kept", "TestHVVAR", "expect_HVVAR_retain_gids", |o| {
        o.text = "BD".into();
        o.retain_gids = true;
    }),
    ("contextual substitution 3", "TestContextSubstFormat3", "", |o| o.all_unicodes = true),
    ("cmap 12", "CmapSubsetTest", "CmapSubsetTest.subset", |o| o.glyphs = vec!["a".into()]),
    ("cmap 14, no selector", "cmap14_font1", "cmap14_font1.no_uvs", |o| o.unicodes = vec![0x4E05]),
    ("cmap 14, default", "cmap14_font1", "cmap14_font1.uvs", |o| o.unicodes = vec![0x4E05, 0xE0100]),
    ("cmap 14, non-default without selector", "cmap14_font1", "cmap14_font1.no_uvs_non_default", |o| o.unicodes = vec![0x4E10]),
    ("cmap 14, non-default", "cmap14_font1", "cmap14_font1.uvs_non_default", |o| o.unicodes = vec![0x4E10, 0xE0100]),
    ("cmap 14, every sequence, default", "cmap14_font1", "cmap14_font1.uvs", |o| {
        o.unicodes = vec![0x4E05];
        o.retain_all_variation_sequences = true;
    }),
    ("cmap 14, every sequence, non-default", "cmap14_font1", "cmap14_font1.uvs_non_default", |o| {
        o.unicodes = vec![0x4E10];
        o.retain_all_variation_sequences = true;
    }),
    ("pair classes, first class 0", "GPOS_PairPos_Format2_PR_2221", "GPOS_PairPos_Format2_ClassDef1_useClass0.subset", |o| {
        o.text = "'!'".into();
        o.layout_features = features(&["test"]);
    }),
    ("pair classes, second class 0", "GPOS_PairPos_Format2_PR_2221", "GPOS_PairPos_Format2_ClassDef2_useClass0.subset", |o| {
        o.text = "'#'".into();
        o.layout_features = features(&["test"]);
    }),
    ("single adjustment without a value", "GPOS_SinglePos_no_value_issue_2312", "GPOS_SinglePos_no_value_issue_2312.subset", |o| {
        o.all_glyphs = true;
        o.glyph_names = true;
    }),
    ("GSUB of a CJK font", "harfbuzz_repacker", "expect_harfbuzz_repacker", |o| {
        o.unicodes = vec![0x53A9];
        o.layout_features = all_features();
    }),
    ("East Asian spacing features", "NotoSansCJKjp-Regular.subset", "", |o| o.all_unicodes = true),
];

/// Differences from the reference we keep: case, table, why.
const ACCEPTED: [(&str, &str, &str); 1] = [(
    "no hinting, CFF",
    "CFF",
    "removing hints writes the charstrings without subroutines; pyftsubset keeps the used ones. The outlines are the same.",
)];

/// Comments are not compared: a dump may leave them out (`docs/spec/20-cli.md`, how `dump` is checked).
#[test]
fn subsets_match_the_expected_dumps_of_the_reference() {
    let Some(root) = suite() else { return };
    let mut found: Vec<(&str, String, String)> = Vec::new();
    for (label, input, expected, set) in CASES {
        let source = root.join("subset/data").join(format!("{input}.ttx"));
        let mut options = SubsetOptions::default();
        set(&mut options);
        let ours = match font_of(&source).and_then(|f| subset(&f, &options)).and_then(|r| dump(&r.font, &DumpOptions::default())) {
            Ok(text) => sections(&without_comments(&text)),
            Err(e) => {
                found.push((label, "all".into(), e.to_string()));
                continue;
            }
        };
        let expected_name = if expected.is_empty() { input } else { expected };
        let text = std::fs::read_to_string(root.join("subset/data").join(format!("{expected_name}.ttx"))).unwrap();
        let theirs = sections(&without_comments(&text));
        assert!(!theirs.is_empty(), "{label}: nothing to compare");
        // The files of the suite hold the tables a test compares; an input is compared whole.
        let extra = ours.keys().filter(|name| expected.is_empty() && !theirs.contains_key(*name));
        for name in theirs.keys().chain(extra) {
            let (a, b) = (theirs.get(name), ours.get(name));
            if a == b {
                continue;
            }
            let detail = match (a, b) {
                (Some(a), Some(b)) => {
                    let at = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
                    format!("line {at}: expected {:?}, got {:?} ({} and {} lines)", a.get(at), b.get(at), a.len(), b.len())
                }
                (Some(_), None) => "missing from the subset".to_string(),
                _ => "not in the reference's subset".to_string(),
            };
            found.push((label, name.clone(), detail));
        }
    }
    let accepted = |case: &str, table: &str| ACCEPTED.iter().any(|(c, t, _)| *c == case && *t == table);
    let new: Vec<String> = found.iter().filter(|(c, t, _)| !accepted(c, t)).map(|(c, t, d)| format!("{c}, {t}: {d}")).collect();
    let gone: Vec<&(&str, &str, &str)> = ACCEPTED.iter().filter(|(c, t, _)| !found.iter().any(|(fc, ft, _)| fc == c && ft == t)).collect();
    assert!(new.is_empty(), "{} differences:\n{}", new.len(), new.join("\n"));
    assert!(gone.is_empty(), "accepted differences that are gone: {gone:?}");
}

#[test]
fn apple_tables_go_when_no_kept_glyph_uses_them() {
    let Some(root) = suite() else { return };
    // `A` and `.notdef` have the properties 0, which is what a font without `prop` means.
    for (input, tag, glyph) in
        [("TestANKR", *b"ankr", "two"), ("TestLCAR-0", *b"lcar", "one"), ("TestOPBD-0", *b"opbd", "one"), ("TestPROP", *b"prop", "A")]
    {
        let font = open(&root, input);
        assert!(font.get(tag).is_some());
        let r = run(&font, |o| o.glyphs = vec![glyph.into()]);
        assert!(r.font.get(tag).is_none(), "{input}");
        assert!(r.dropped.iter().any(|d| d.tag == tag && d.reason == "empty after subsetting"), "{input}: {:?}", r.dropped);
    }
}

#[test]
fn apple_tables_come_back_whole_when_every_glyph_stays() {
    let Some(root) = suite() else { return };
    for (input, name) in [
        ("TestANKR", "ankr"),
        ("TestBSLN-0", "bsln"),
        ("TestBSLN-2", "bsln"),
        ("TestLCAR-0", "lcar"),
        ("TestLCAR-1", "lcar"),
        ("TestOPBD-0", "opbd"),
        ("TestOPBD-1", "opbd"),
    ] {
        let font = open(&root, input);
        let r = run(&font, |o| {
            o.all_glyphs = true;
            o.glyph_names = true;
        });
        assert_eq!(table(&r.font, name), table(&font, name), "{input}");
    }
}

#[test]
fn color_and_bitmap_fonts_keep_only_what_the_kept_glyphs_draw() {
    let Some(root) = suite() else { return };
    let bungee = open(&root, "BungeeColor-Regular");
    let r = run(&bungee, |o| {
        o.glyphs = vec!["Agrave".into()];
        o.glyph_names = true;
    });
    let expected =
        [".notdef", "A", "grave", "Agrave", ".notdef.alt001", ".notdef.alt002", "A.alt002", "Agrave.alt001", "Agrave.alt002", "grave.alt002"];
    assert_eq!(r.retained, expected);
    // The composite outline of Agrave uses grave, whose color layers are not needed for it.
    let colr = table(&r.font, "COLR");
    assert!(colr.contains(r#"<ColorGlyph name=".notdef">"#) && colr.contains(r#"<ColorGlyph name="Agrave">"#), "{colr}");
    assert!(!colr.contains(r#"<ColorGlyph name="grave">"#), "{colr}");

    let google = open(&root, "google_color");
    let one = run(&google, |o| o.gids = vec![0, 1]);
    let cbdt = table(&one.font, "CBDT");
    assert!(one.font.get(*b"CBLC").is_some() && cbdt.contains(r#"name="x""#) && !cbdt.contains(r#"name="y""#), "{cbdt}");
    let cbdt = table(&run(&google, |o| o.all_unicodes = true).font, "CBDT");
    assert!(cbdt.contains(r#"name="x""#) && cbdt.contains(r#"name="y""#), "{cbdt}");
}

#[test]
fn a_math_variant_loses_the_construction_that_leads_past_the_subset() {
    let Some(root) = suite() else { return };
    let r = run(&open(&root, "test_math_closure"), |o| {
        o.text = "A".into();
        o.glyph_names = true;
    });
    assert!(r.retained.iter().any(|n| n == "A.size1") && !r.retained.iter().any(|n| n == "A.size2"), "{:?}", r.retained);
    let math = table(&r.font, "MATH");
    assert_eq!(math.matches("<VertGlyphConstruction ").count(), 1, "{math}");
    let covered = math.split("<VertGlyphCoverage").nth(1).and_then(|t| t.split("</VertGlyphCoverage>").next()).unwrap();
    assert_eq!(covered.matches("<Glyph ").count(), 1, "{math}");
    assert!(covered.contains(r#"<Glyph value="A"/>"#) && !math.contains("A.size2"), "{math}");
}

#[test]
fn kept_glyph_ids_leave_empty_glyphs_in_every_outline_format() {
    let Some(root) = suite() else { return };
    let b = |o: &mut SubsetOptions| {
        o.glyphs = vec!["B".into()];
        o.glyph_names = true;
        o.retain_gids = true;
    };
    let ttf = run(&open(&root, "TestTTF-Regular"), b);
    assert_eq!(ttf.retained, [".notdef", "A", "B"]);
    let hmtx = table(&ttf.font, "hmtx");
    assert!(hmtx.contains(r#"<mtx name="A" width="0" lsb="0"/>"#) && hmtx.contains(r#"<mtx name="B" width="400" lsb="132"/>"#), "{hmtx}");
    let glyf = table(&ttf.font, "glyf");
    assert!(glyf.contains(r#"<TTGlyph name="A"/>"#) && glyf.contains(r#"<TTGlyph name="B" xMin="#), "{glyf}");

    // The line after a charstring's opening tag: its first operator, or its closing tag.
    let first_line = |text: &str, glyph: &str| {
        let open = format!(r#"<CharString name="{glyph}""#);
        text.lines().skip_while(|l| !l.trim_start().starts_with(&open)).nth(1).unwrap().trim().to_string()
    };
    let otf = run(&open(&root, "TestOTF-Regular"), b);
    assert_eq!(otf.retained, [".notdef", "A", "B"]);
    let cff = table(&otf.font, "CFF");
    assert_eq!(first_line(&cff, "A"), "endchar");
    assert_ne!(first_line(&cff, "B"), "endchar");
    assert!(table(&otf.font, "hmtx").contains(r#"<mtx name="A" width="0" lsb="0"/>"#));

    let cff2 = font_of(&root.join("varLib/data/master_ttx_varfont_otf/TestCFF2VF.ttx")).unwrap();
    let r = run(&cff2, |o| {
        o.glyphs = vec!["T".into()];
        o.retain_gids = true;
    });
    assert_eq!(r.retained.len(), 3);
    let hmtx = table(&r.font, "hmtx");
    assert!(hmtx.contains(r#"<mtx name="glyph00001" width="0" lsb="0"/>"#) && hmtx.contains(r#"<mtx name="T" width="600" lsb="41"/>"#), "{hmtx}");
    let cff = table(&r.font, "CFF2");
    assert_eq!(first_line(&cff, "glyph00001"), "</CharString>", "{cff}");
    assert_ne!(first_line(&cff, "T"), "</CharString>", "{cff}");
}

/// The name IDs a font's `name` table has records for.
fn name_ids(font: &SfntFont) -> BTreeSet<u16> {
    let name = font.get(*b"name").unwrap();
    let u16_at = |at: usize| u16::from_be_bytes([name[at], name[at + 1]]);
    (0..usize::from(u16_at(2))).map(|i| u16_at(6 + 12 * i + 6)).collect()
}

#[test]
fn names_that_other_tables_use_survive() {
    let Some(root) = suite() else { return };
    // The labels of a character variant.
    let andika = open(&root, "Andika-Regular.subset");
    let r = run(&andika, |o| {
        o.all_glyphs = true;
        o.glyph_names = true;
        o.layout_features = features(&["cv43"]);
    });
    assert!(name_ids(&andika).iter().any(|id| *id > 255));
    assert_eq!(name_ids(&r.font), name_ids(&andika));

    // Axis, instance and axis value names that share the IDs obfuscation overwrites.
    let silly = open(&root, "PreserveSillyNamesTest");
    let in_use = |font: &SfntFont| {
        let mut only = SfntFont::new(Flavour::TrueType);
        for tag in [*b"STAT", *b"fvar"] {
            only.insert(tag, font.get(tag).unwrap().to_vec());
        }
        super::var::name_ids_in_use(&only)
    };
    assert!(in_use(&silly).contains(&1) && in_use(&silly).contains(&16));
    let r = run(&silly, |o| {
        o.all_glyphs = true;
        o.obfuscate_names = true;
    });
    let used = in_use(&r.font);
    assert!(used.iter().all(|id| *id >= 256 || *id == 5), "{used:?}");
    assert!(used.is_subset(&name_ids(&r.font)), "{used:?} not all in the name table");
}

#[test]
fn text_past_the_bmp_bounds_and_context_follow_the_options() {
    let Some(root) = suite() else { return };
    let r = run(&open(&root, "TestTTF-Regular_non_BMP_char"), |o| o.text = "A\u{1F6D2}".into());
    assert_eq!(r.retained, [".notdef", "A", "u1F6D2"]);

    for input in ["TestTTF-Regular", "TestOTF-Regular"] {
        let font = open(&root, input);
        let bounds = |f: &SfntFont| f.get(*b"head").unwrap()[36..44].to_vec();
        assert_eq!(bounds(&run(&font, |o| o.all_glyphs = true).font), bounds(&font), "{input}");
        let r = run(&font, |o| {
            o.all_glyphs = true;
            o.recalc_bounds = true;
        });
        let expected: Vec<u8> = [132i16, 304, 365, 567].iter().flat_map(|v| v.to_be_bytes()).collect();
        assert_eq!(bounds(&r.font), expected, "{input}");
    }

    let lobster = open(&root, "Lobster.subset");
    let max_context = |recalc: bool| {
        let r = run(&lobster, |o| {
            o.drop_tables = DEFAULT_DROP_TABLES.into_iter().chain([*b"GSUB", *b"GPOS"]).collect::<Vec<Tag>>();
            o.recalc_max_context = recalc;
        });
        r.font.get(*b"OS/2").unwrap()[94..96].to_vec()
    };
    assert_eq!((max_context(false), max_context(true)), (vec![0, 3], vec![0, 0]));
}

#[test]
fn a_subset_without_outlines_has_a_glyf_table_of_one_byte() {
    let Some(root) = suite() else { return };
    let font = font_of(&root.join("ttLib/data/TestTTF-Regular.ttx")).unwrap();
    let r = run(&font, |o| o.glyphs = vec![".notdef".into(), "space".into()]);
    assert_eq!(r.retained, [".notdef", "space"]);
    assert_eq!(r.font.get(*b"glyf").unwrap(), [0]);
    assert!(r.font.get(*b"loca").unwrap().iter().all(|b| *b == 0));
}

// ── Fonts built here ──

/// A font of `.notdef` and `glyphs` (name, code point or 0), without layout tables.
fn built(glyphs: &[(&str, u32)]) -> SfntFont {
    let mut f = Font::new("Fixture Subset");
    f.glyphs.retain(|g| g.name == ".notdef");
    for (name, cp) in glyphs {
        f.add_glyph(name, if *cp == 0 { vec![] } else { vec![*cp] }, 500.0).unwrap();
    }
    let out = compile(&f, &f.default_target().unwrap(), CompileFlavour::TrueType, &Options::default()).unwrap();
    let mut font = read(&out.bytes, 0).unwrap();
    for tag in [*b"GDEF", *b"GSUB", *b"GPOS", *b"kern"] {
        font.remove(tag);
    }
    font
}

/// `font` with the tables of a TTX fragment.
fn with(font: SfntFont, tables: &str) -> SfntFont {
    import(font, &format!("<ttFont>{tables}</ttFont>"), &ImportOptions { keep_bounds: true, ..ImportOptions::default() }).unwrap()
}

/// The elements of a TTX text one per item, without comments and indentation.
fn plain(text: &str) -> Vec<String> {
    text.replace("><", ">\n<").lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("<!--")).map(String::from).collect()
}

/// A layout table with one script, whose default language uses every feature. `features` are
/// tags with the content of their `Feature` element.
fn layout(tag: &str, version: &str, features: &[(&str, &str)], lookups: &str, variations: &str) -> String {
    let indices: String = (0..features.len()).map(|i| format!(r#"<FeatureIndex index="{i}" value="{i}"/>"#)).collect();
    let records: String = features
        .iter()
        .enumerate()
        .map(|(i, (tag, body))| format!(r#"<FeatureRecord index="{i}"><FeatureTag value="{tag}"/><Feature>{body}</Feature></FeatureRecord>"#))
        .collect();
    format!(
        r#"<{tag}><Version value="{version}"/><ScriptList><ScriptRecord index="0"><ScriptTag value="DFLT"/><Script><DefaultLangSys><ReqFeatureIndex value="65535"/>{indices}</DefaultLangSys></Script></ScriptRecord></ScriptList><FeatureList>{records}</FeatureList><LookupList>{lookups}</LookupList>{variations}</{tag}>"#
    )
}

const RVRN: &str = r#"<Lookup index="0"><LookupType value="1"/><LookupFlag value="0"/><SingleSubst index="0"><Substitution in="dollar" out="dollar.rvrn"/></SingleSubst></Lookup>"#;
const DLIG: &str = r#"<Lookup index="1"><LookupType value="4"/><LookupFlag value="0"/><LigatureSubst index="0"><LigatureSet glyph="f"><Ligature components="f" glyph="f_f"/></LigatureSet></LigatureSubst></Lookup>"#;

/// `FeatureVariations` of (minimum, maximum, substitution element) records.
fn variations(records: &[(&str, &str, &str)]) -> String {
    let records: String = records
        .iter()
        .enumerate()
        .map(|(i, (min, max, substitution))| {
            format!(
                r#"<FeatureVariationRecord index="{i}"><ConditionSet><ConditionTable index="0" Format="1"><AxisIndex value="0"/><FilterRangeMinValue value="{min}"/><FilterRangeMaxValue value="{max}"/></ConditionTable></ConditionSet>{substitution}</FeatureVariationRecord>"#
            )
        })
        .collect();
    format!(r#"<FeatureVariations><Version value="0x00010000"/>{records}</FeatureVariations>"#)
}

/// A substitution of the feature at `index` by one with lookup 0.
fn substitution(index: usize) -> String {
    format!(
        r#"<FeatureTableSubstitution><Version value="0x00010000"/><SubstitutionRecord index="0"><FeatureIndex value="{index}"/><Feature><LookupListIndex index="0" value="0"/></Feature></SubstitutionRecord></FeatureTableSubstitution>"#
    )
}

/// The reference's `test_subset_feature_variations_null_substitution`: a record without
/// substitutions that comes first ends the search at its location, so it stays; one at the end
/// changes nothing and goes.
#[test]
fn a_feature_variation_record_without_substitutions_stays_unless_it_is_last() {
    let base = built(&[("f", 0x66), ("f_f", 0), ("dollar", 0x24), ("dollar.rvrn", 0)]);
    let dlig = ("dlig", r#"<LookupListIndex index="0" value="1"/>"#);
    let empty = r#"<FeatureTableSubstitution><Version value="0x00010000"/></FeatureTableSubstitution>"#;
    let (old, new) = (substitution(1), substitution(0));
    // A null offset, and a substitution table without records.
    for none in ["", empty] {
        let records = [("0.5", "1.0", none), ("0.20886", "1.0", old.as_str()), ("-1.0", "0.0", none)];
        let gsub = layout("GSUB", "0x00010001", &[dlig, ("rvrn", "")], &format!("{RVRN}{DLIG}"), &variations(&records));
        let font = with(base.clone(), &gsub);

        let r = run(&font, |o| {
            o.text = "f$".into();
            o.glyph_names = true;
        });
        assert_eq!(r.retained, [".notdef", "f", "dollar", "dollar.rvrn"], "dlig is not a default feature, rvrn is");
        let records = [("0.5", "1.0", none), ("0.20886", "1.0", new.as_str())];
        let expected = layout("GSUB", "0x00010001", &[("rvrn", "")], RVRN, &variations(&records));
        assert_eq!(plain(&table(&r.font, "GSUB")), plain(&expected));

        let r = run(&font, |o| {
            o.text = "f$".into();
            o.glyph_names = true;
            o.layout_features = Some(DEFAULT_LAYOUT_FEATURES.iter().filter(|t| **t != "rvrn").map(|t| t.to_string()).collect());
        });
        assert_eq!(r.retained, [".notdef", "f", "dollar"]);
        assert_eq!(plain(&table(&r.font, "GSUB")), plain(&layout("GSUB", "0x00010000", &[], "", "")));
    }
}

/// `GPOS` with the single adjustment subtable `subtable` in the feature `kern`.
fn single_adjustment(subtable: &str) -> String {
    let lookup = format!(r#"<Lookup index="0"><LookupType value="1"/><LookupFlag value="0"/>{subtable}</Lookup>"#);
    layout("GPOS", "0x00010000", &[("kern", r#"<LookupListIndex index="0" value="0"/>"#)], &lookup, "")
}

const SUBSET_COVERAGE: &str = r#"<Coverage><Glyph value="a"/><Glyph value="c"/></Coverage>"#;

#[test]
fn single_adjustments_that_became_equal_share_one_value() {
    let base = built(&[("a", 0x61), ("b", 0x62), ("c", 0x63)]);
    let keep = |o: &mut SubsetOptions| {
        o.text = "ac".into();
        o.glyph_names = true;
    };
    let input = single_adjustment(
        r#"<SinglePos index="0" Format="2"><Coverage><Glyph value="a"/><Glyph value="b"/><Glyph value="c"/></Coverage><ValueFormat value="4"/><Value index="0" XAdvance="-50"/><Value index="1" XAdvance="-40"/><Value index="2" XAdvance="-50"/></SinglePos>"#,
    );
    let r = run(&with(base.clone(), &input), keep);
    let expected = single_adjustment(&format!(
        r#"<SinglePos index="0" Format="1">{SUBSET_COVERAGE}<ValueFormat value="4"/><Value XAdvance="-50"/></SinglePos>"#
    ));
    assert_eq!(plain(&table(&r.font, "GPOS")), plain(&expected));

    // The same with the value format 0, so the records take no bytes: the subtable moves nothing
    // but still stands before any later one. TTX text cannot hold the record count.
    let mut font = base;
    let mut gpos = Vec::new();
    for v in
        [1u16, 0, 10, 30, 44, 1, 0x4446, 0x4C54, 8, 4, 0, 0, 0xFFFF, 1, 0, 1, 0x6B65, 0x726E, 8, 0, 1, 0, 1, 4, 1, 0, 1, 8, 2, 8, 0, 3, 1, 3, 1, 2, 3]
    {
        gpos.extend_from_slice(&v.to_be_bytes());
    }
    font.insert(*b"GPOS", gpos);
    let r = run(&font, keep);
    let expected = single_adjustment(&format!(r#"<SinglePos index="0" Format="1">{SUBSET_COVERAGE}<ValueFormat value="0"/></SinglePos>"#));
    assert_eq!(plain(&table(&r.font, "GPOS")), plain(&expected));
}

#[test]
fn a_gdef_table_with_a_null_variation_store_takes_the_lowest_version() {
    let base = built(&[("a", 0x61), ("b", 0x62)]);
    for (classed, kept) in [("a", true), ("b", false)] {
        let gdef = |version: &str| {
            format!(r#"<GDEF><Version value="{version}"/><GlyphClassDef><ClassDef glyph="{classed}" class="1"/></GlyphClassDef></GDEF>"#)
        };
        let r = run(&with(base.clone(), &gdef("0x00010003")), |o| {
            o.text = "a".into();
            o.glyph_names = true;
        });
        assert_eq!(r.font.get(*b"GDEF").is_some(), kept);
        if kept {
            assert_eq!(plain(&table(&r.font, "GDEF")), plain(&gdef("0x00010000")));
        }
    }
}

#[test]
fn an_empty_size_feature_stays_and_an_empty_stylistic_set_goes() {
    let size = (
        "size",
        r#"<FeatureParamsSize><DesignSize value="10.0"/><SubfamilyID value="0"/><SubfamilyNameID value="0"/><RangeStart value="0.0"/><RangeEnd value="0.0"/></FeatureParamsSize>"#,
    );
    let gpos = layout("GPOS", "0x00010000", &[size], "", "");
    let ss01 = (
        "ss01",
        r#"<FeatureParamsStylisticSet><Version value="0"/><UINameID value="256"/></FeatureParamsStylisticSet><LookupListIndex index="0" value="0"/>"#,
    );
    let lookup = r#"<Lookup index="0"><LookupType value="1"/><LookupFlag value="0"/><SingleSubst index="0"><Substitution in="b" out="b.ss01"/></SingleSubst></Lookup>"#;
    let gsub = layout("GSUB", "0x00010000", &[ss01], lookup, "");
    let font = with(built(&[("a", 0x61), ("b", 0x62), ("b.ss01", 0)]), &format!("{gpos}{gsub}"));
    let r = run(&font, |o| {
        o.text = "a".into();
        o.glyph_names = true;
        o.layout_features = all_features();
    });
    assert_eq!(plain(&table(&r.font, "GPOS")), plain(&gpos));
    assert_eq!(plain(&table(&r.font, "GSUB")), plain(&layout("GSUB", "0x00010000", &[], "", "")));
}
