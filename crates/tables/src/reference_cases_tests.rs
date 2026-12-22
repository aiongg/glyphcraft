//! Merge, units per em, `hhea`/`vhea` and malformed input against the tests of fontTools
//! (<https://github.com/fonttools/fonttools>, MIT License, the commit `xtask/corpus.toml` pins):
//! `Tests/merge/merge_test.py`, `Tests/ttLib/scaleUpem_test.py`, and `_h_h_e_a_test.py`,
//! `_v_h_e_a_test.py`, `_g_l_y_f_test.py` and `_h_m_t_x_test.py` under `Tests/ttLib/tables`.
//! The cases that read the suite's files skip without the corpus.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::merge::{MergeOptions, merge};
use crate::sfnt::{Flavour, SfntFont};
use crate::transform::{TransformOptions, transform};
use crate::ttx::{DumpOptions, ImportOptions, dump, import, without_comments};

fn corpus() -> Option<PathBuf> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fonttools/Tests");
    let found = root.is_dir().then_some(root);
    if found.is_none() {
        eprintln!("skipped: corpus not fetched");
    }
    found
}

fn from_ttx(flavour: Flavour, text: &str) -> crate::Result<SfntFont> {
    import(SfntFont::new(flavour), text, &ImportOptions::default())
}

fn text_of(root: &std::path::Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

/// The table elements of a TTX document by name, lines without trailing spaces.
fn tables_of(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut open: Option<(String, String)> = None;
    for line in text.lines().map(str::trim_end) {
        match &mut open {
            Some((name, body)) => {
                if line.strip_prefix("  </").and_then(|l| l.strip_suffix('>')) == Some(name.as_str()) {
                    out.insert(name.clone(), std::mem::take(body));
                    open = None;
                } else if !line.is_empty() {
                    body.push_str(line);
                    body.push('\n');
                }
            }
            None => {
                if let Some(start) = line.strip_prefix("  <")
                    && !start.starts_with(['/', ' ', '!'])
                    && !start.ends_with("/>")
                {
                    let name = start.split([' ', '>']).next().unwrap_or_default();
                    open = Some((name.to_string(), String::new()));
                }
            }
        }
    }
    out
}

/// The names of the tables of `expected` (but `skip`) that `font` dumps differently, comments
/// aside: a dump may leave them out (`docs/spec/20-cli.md`, how `dump` is checked).
fn differing(font: &SfntFont, expected: &str, skip: &[&str]) -> Vec<String> {
    let got = tables_of(&without_comments(&dump(font, &DumpOptions::default()).unwrap()));
    let want = tables_of(&without_comments(expected));
    assert!(!want.is_empty(), "no tables read from the expected dump");
    want.iter().filter(|(name, body)| !skip.contains(&name.as_str()) && got.get(*name) != Some(*body)).map(|(name, _)| name.clone()).collect()
}

fn at_upem(root: &std::path::Path, font: &str, upem: u16) -> SfntFont {
    let bytes = std::fs::read(root.join("ttLib/data").join(font)).unwrap();
    let font = crate::sfnt::read(&bytes, 0).unwrap();
    transform(&font, &TransformOptions { units_per_em: Some(upem), ..TransformOptions::default() }).unwrap()
}

#[test]
fn units_per_em_of_the_reference_fonts_match_its_expected_dumps() {
    let Some(root) = corpus() else { return };
    // `VARC` is dumped as bytes here; `subset/varc_tests.rs` compares its values.
    for (font, upem, expected) in [("I.ttf", 512, "I-512upem.ttx"), ("varc-ac00-ac01.ttf", 500, "varc-ac00-ac01-500upem.ttx")] {
        let scaled = at_upem(&root, font, upem);
        let differences = differing(&scaled, &text_of(&root, &format!("ttLib/data/{expected}")), &["VARC"]);
        assert_eq!(differences, Vec::<String>::new(), "{font}");
    }
    // The reference only asks that the CFF font scales.
    let otf = at_upem(&root, "I.otf", 512);
    assert_eq!(otf.get(*b"head").and_then(|h| h.get(18..20)), Some(&512u16.to_be_bytes()[..]));
}

/// The largest advance, the two smallest side bearings and the largest extent.
fn extremes(font: &SfntFont, tag: &[u8; 4]) -> [i32; 4] {
    let table = font.get(*tag).unwrap();
    let word = |at: usize| [table[at], table[at + 1]];
    [
        i32::from(u16::from_be_bytes(word(10))),
        i16::from_be_bytes(word(12)).into(),
        i16::from_be_bytes(word(14)).into(),
        i16::from_be_bytes(word(16)).into(),
    ]
}

#[test]
fn header_extremes_are_recalculated_for_truetype_cff_and_empty_glyphs() {
    let Some(root) = corpus() else { return };
    for (tag, name, flavour, expected) in [
        (b"hhea", "_h_h_e_a_recalc_TTF", Flavour::TrueType, [600, -56, 100, 400]),
        (b"hhea", "_h_h_e_a_recalc_OTF", Flavour::Cff, [600, -56, 100, 400]),
        (b"hhea", "_h_h_e_a_recalc_empty", Flavour::Cff, [600, 0, 0, 0]),
        (b"vhea", "_v_h_e_a_recalc_TTF", Flavour::TrueType, [900, 200, 377, 312]),
        (b"vhea", "_v_h_e_a_recalc_OTF", Flavour::Cff, [900, 200, 377, 312]),
        (b"vhea", "_v_h_e_a_recalc_empty", Flavour::Cff, [900, 0, 0, 0]),
    ] {
        let font = from_ttx(flavour, &text_of(&root, &format!("ttLib/tables/data/{name}.ttx"))).unwrap();
        assert_eq!(extremes(&font, tag), expected, "{name}");
    }
}

#[test]
fn merging_the_two_cff_fonts_gives_the_reference_font() {
    let Some(root) = corpus() else { return };
    let font = |name: &str| from_ttx(Flavour::Cff, &text_of(&root, &format!("merge/data/{name}.ttx"))).unwrap();
    let mut merged = merge(&[font("CFFFont1"), font("CFFFont2")], &MergeOptions::default()).unwrap();
    // The merged table is subroutinised again (`merge/cff.rs`); the reference leaves it expanded.
    let expanded = glyphcraft_cff::subr::desubroutinize_table(merged.get(*b"CFF ").unwrap(), false).unwrap();
    merged.insert(*b"CFF ", expanded);
    // `head` carries the time of the merge and the checksum of the reference's file.
    let differences = differing(&merged, &text_of(&root, "merge/data/CFFFont_expected.ttx"), &["head"]);
    assert_eq!(differences, Vec::<String>::new());
}

/// A composite glyph `name` of one component.
fn composite(name: &str, of: &str) -> String {
    format!(r#"<TTGlyph name="{name}" xMin="0" yMin="0" xMax="0" yMax="0"><component glyphName="{of}" x="5" y="5" flags="0x4"/></TTGlyph>"#)
}

#[test]
fn components_that_lead_back_to_their_glyph_are_refused() {
    for glyphs in [composite("A", "A"), composite("A", "B") + &composite("B", "A")] {
        let text = format!(r#"<ttFont><GlyphOrder><GlyphID name="A"/><GlyphID name="B"/></GlyphOrder><glyf>{glyphs}</glyf></ttFont>"#);
        let error = from_ttx(Flavour::TrueType, &text).unwrap_err().to_string();
        assert!(error.contains("recursive"), "{error}");
    }
}

#[test]
fn a_negative_advance_is_not_written() {
    let text = r#"<ttFont><GlyphOrder><GlyphID name=".notdef"/></GlyphOrder><hmtx><mtx name=".notdef" width="-1" lsb="0"/></hmtx></ttFont>"#;
    assert!(from_ttx(Flavour::TrueType, text).is_err());
}
