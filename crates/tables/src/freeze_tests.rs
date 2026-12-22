//! Feature freezing on a font built in code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;

use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_model::{Font, Path, Shape};
use read_fonts::tables::cmap::Cmap;
use read_fonts::{FontData, FontRead};
use write_fonts::dump_table;
use write_fonts::tables::gsub as wsub;
use write_fonts::tables::layout as wl;
use write_fonts::types::{GlyphId16, Tag as WTag};

use super::{FreezeOptions, Remapped, default_suffix, freeze_features};
use crate::TablesError;
use crate::reorder::glyph_names;
use crate::sfnt::{SfntFont, read};

/// Glyph name, code point (0 for none).
const GLYPHS: [(&str, u32); 9] =
    [("a", 0x61), ("b", 0x62), ("f", 0x66), ("i", 0x69), ("a.sc", 0), ("a.sc.ss01", 0), ("b.alt", 0), ("b.alt2", 0), ("f_i", 0)];

struct Ids(BTreeMap<String, u16>);

impl Ids {
    fn new(font: &SfntFont) -> Self {
        Ids(glyph_names(font).unwrap().into_iter().enumerate().map(|(i, n)| (n, i as u16)).collect())
    }

    fn g(&self, name: &str) -> GlyphId16 {
        GlyphId16::new(self.0[name])
    }

    fn cov(&self, name: &str) -> wl::CoverageTable {
        wl::CoverageTable::format_1(vec![self.g(name)])
    }
}

/// GSUB: smcp a → a.sc (0), ss01 a.sc → a.sc.ss01 (1), salt b → [b.alt b.alt2] (2), liga f i →
/// f_i (3). latn's default system has every feature, latn TRK salt only, DFLT smcp only.
fn gsub(ids: &Ids) -> Vec<u8> {
    let flag = wl::LookupFlag::empty();
    let single = |from: &str, to: &str| {
        wsub::SubstitutionLookup::Single(wl::Lookup::new(flag, vec![wsub::SingleSubst::format_2(ids.cov(from), vec![ids.g(to)])]))
    };
    let alt = wsub::SubstitutionLookup::Alternate(wl::Lookup::new(
        flag,
        vec![wsub::AlternateSubstFormat1::new(ids.cov("b"), vec![wsub::AlternateSet::new(vec![ids.g("b.alt"), ids.g("b.alt2")])])],
    ));
    let liga = wsub::SubstitutionLookup::Ligature(wl::Lookup::new(
        flag,
        vec![wsub::LigatureSubstFormat1::new(ids.cov("f"), vec![wsub::LigatureSet::new(vec![wsub::Ligature::new(ids.g("f_i"), vec![ids.g("i")])])])],
    ));
    let feature = |tag: &[u8; 4], lookups: Vec<u16>| wl::FeatureRecord::new(WTag::new(tag), wl::Feature::new(None, lookups));
    let features =
        wl::FeatureList::new(vec![feature(b"liga", vec![3]), feature(b"salt", vec![2]), feature(b"smcp", vec![0]), feature(b"ss01", vec![1])]);
    let scripts = wl::ScriptList::new(vec![
        wl::ScriptRecord::new(WTag::new(b"DFLT"), wl::Script::new(Some(wl::LangSys::new(vec![2])), vec![])),
        wl::ScriptRecord::new(
            WTag::new(b"latn"),
            wl::Script::new(Some(wl::LangSys::new(vec![0, 1, 2, 3])), vec![wl::LangSysRecord::new(WTag::new(b"TRK "), wl::LangSys::new(vec![1]))]),
        ),
    ]);
    let table = wsub::Gsub::new(scripts, features, wl::LookupList::new(vec![single("a", "a.sc"), single("a.sc", "a.sc.ss01"), alt, liga]));
    dump_table(&table).unwrap()
}

fn font() -> (SfntFont, Ids) {
    let mut f = Font::new("Freeze Test");
    f.glyphs.retain(|g| g.name == ".notdef");
    for (i, (name, cp)) in GLYPHS.iter().enumerate() {
        let cps = if *cp == 0 { vec![] } else { vec![*cp] };
        f.add_glyph(name, cps, 500.0).unwrap();
        let x = 10.0 * (i + 1) as f64;
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(x, 0.0, x + 200.0, 700.0)));
    }
    let out = compile(&f, &f.default_target().unwrap(), Flavour::TrueType, &Options::default()).unwrap();
    let mut font = read(&out.bytes, 0).unwrap();
    for tag in [*b"GDEF", *b"GSUB", *b"GPOS", *b"kern"] {
        font.remove(tag);
    }
    let ids = Ids::new(&font);
    font.insert(*b"GSUB", gsub(&ids));
    (font, ids)
}

fn options(features: &[&str]) -> FreezeOptions {
    FreezeOptions { features: features.iter().map(|f| f.to_string()).collect(), ..FreezeOptions::default() }
}

fn glyph_of(font: &SfntFont, cp: u32) -> u16 {
    let cmap = Cmap::read(FontData::new(font.get(*b"cmap").unwrap())).unwrap();
    cmap.map_codepoint(cp).unwrap().to_u32() as u16
}

/// Windows English text of a name ID.
fn name_text(font: &SfntFont, id: u16) -> String {
    let (_, records, _) = crate::patch::names::parse(font.get(*b"name").unwrap()).unwrap();
    records.iter().find(|r| r.id == id && r.platform == 3).and_then(|r| r.text.clone()).unwrap_or_default()
}

#[test]
fn a_frozen_feature_points_the_character_at_its_substitute() {
    let (font, ids) = font();
    let frozen = freeze_features(&font, &options(&["smcp"])).unwrap();
    assert_eq!(frozen.remapped, vec![Remapped { codepoint: 0x61, from: "a".into(), to: "a.sc".into() }]);
    assert_eq!(frozen.script, "latn");
    assert_eq!(frozen.lookups, vec![0]);
    assert_eq!(glyph_of(&frozen.font, 0x61), ids.g("a.sc").to_u16());
    assert_eq!(glyph_of(&frozen.font, 0x62), ids.g("b").to_u16());
    assert_eq!(frozen.font.get(*b"GSUB"), font.get(*b"GSUB"), "GSUB is kept");
    assert_eq!(frozen.font.get(*b"name"), font.get(*b"name"), "names change only when asked");
}

#[test]
fn lookups_chain_and_alternates_take_their_first_choice() {
    let (font, ids) = font();
    let frozen = freeze_features(&font, &options(&["ss01", "smcp", "salt"])).unwrap();
    assert_eq!(frozen.lookups, vec![0, 1, 2]);
    assert_eq!(glyph_of(&frozen.font, 0x61), ids.g("a.sc.ss01").to_u16());
    assert_eq!(glyph_of(&frozen.font, 0x62), ids.g("b.alt").to_u16());

    // ss01 alone reaches nothing: no character maps to a.sc.
    let frozen = freeze_features(&font, &options(&["ss01"])).unwrap();
    assert!(frozen.remapped.is_empty());
    assert_eq!(frozen.font.get(*b"cmap"), font.get(*b"cmap"));
}

#[test]
fn ligatures_are_reported_not_frozen() {
    let (font, _) = font();
    let frozen = freeze_features(&font, &options(&["liga"])).unwrap();
    assert!(frozen.remapped.is_empty());
    assert!(frozen.skipped.iter().any(|s| s.contains("lookup 3") && s.contains("ligature")), "{:?}", frozen.skipped);
}

#[test]
fn script_and_language_choose_the_features() {
    let (font, ids) = font();
    let trk = FreezeOptions { lang: Some("TRK".into()), ..options(&["salt"]) };
    let frozen = freeze_features(&font, &trk).unwrap();
    assert_eq!(frozen.language.as_deref(), Some("TRK"));
    assert_eq!(glyph_of(&frozen.font, 0x62), ids.g("b.alt").to_u16());

    let err = freeze_features(&font, &FreezeOptions { lang: Some("TRK".into()), ..options(&["smcp"]) }).unwrap_err();
    assert!(matches!(&err, TablesError::BadOptions(m) if m.contains("smcp") && m.contains("salt")), "{err}");
    let err = freeze_features(&font, &FreezeOptions { script: Some("DFLT".into()), ..options(&["ss01"]) }).unwrap_err();
    assert!(matches!(err, TablesError::BadOptions(_)));
    let err = freeze_features(&font, &FreezeOptions { script: Some("cyrl".into()), ..options(&["smcp"]) }).unwrap_err();
    assert!(matches!(&err, TablesError::BadOptions(m) if m.contains("cyrl") && m.contains("latn")), "{err}");
}

#[test]
fn unknown_and_malformed_feature_tags_are_refused() {
    let (font, _) = font();
    let err = freeze_features(&font, &options(&["smcp", "onum"])).unwrap_err();
    assert!(matches!(&err, TablesError::BadOptions(m) if m.contains("onum")), "{err}");
    assert!(matches!(freeze_features(&font, &options(&["toolong"])), Err(TablesError::BadOptions(_))));
    assert!(matches!(freeze_features(&font, &options(&[])), Err(TablesError::BadOptions(_))));
}

#[test]
fn names_take_the_replacements_the_suffix_and_the_frozen_features() {
    let (font, _) = font();
    let opts = FreezeOptions {
        suffix: Some("SC".into()),
        replace_names: vec![("Freeze".into(), "Frost".into())],
        info: true,
        zap_names: true,
        ..options(&["smcp"])
    };
    let frozen = freeze_features(&font, &opts).unwrap();
    assert!(frozen.names_changed > 0);
    assert_eq!(name_text(&frozen.font, 1), "Frost Test SC");
    assert!(name_text(&frozen.font, 4).starts_with("Frost Test SC"), "{}", name_text(&frozen.font, 4));
    let ps = name_text(&frozen.font, 6);
    assert!(ps.starts_with("FrostTestSC") && !ps.contains(' '), "{ps}");
    assert!(name_text(&frozen.font, 5).ends_with("; frozen features: smcp (latn)"), "{}", name_text(&frozen.font, 5));
    let post = frozen.font.get(*b"post").unwrap();
    assert_eq!(post.len(), 32);
    assert_eq!(&post[..4], &[0, 3, 0, 0]);
    assert_eq!(default_suffix(&["smcp".into(), "c2sc".into()]), "smcp c2sc");
}

#[test]
fn a_font_without_gsub_is_refused() {
    let (mut font, _) = font();
    font.remove(*b"GSUB");
    assert!(matches!(freeze_features(&font, &options(&["smcp"])), Err(TablesError::MissingTable(_))));
}
