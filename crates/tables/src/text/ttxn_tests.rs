//! The normalised dump hides what differs between two builds of the same font: the order of the
//! lookups in the lookup list, Extension wrapping, and the glyph order of `post` names.

use super::*;
use crate::sfnt::Flavour;
use write_fonts::dump_table;
use write_fonts::tables::gpos as wpos;
use write_fonts::tables::layout as wl;
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::post::Post;
use write_fonts::types::{GlyphId16, Tag as WTag};

const NAMES: [&str; 6] = [".notdef", "A", "Aacute", "V", "W", "acute"];

fn g(i: u16) -> GlyphId16 {
    GlyphId16::new(i)
}

fn cov(ids: &[u16]) -> wl::CoverageTable {
    wl::CoverageTable::format_1(ids.iter().map(|i| g(*i)).collect())
}

/// `[A Aacute] [V W] -60` as one class-pair subtable, plain or wrapped in an Extension lookup.
fn kern_lookup(extension: bool) -> wpos::PositionLookup {
    let zero = || wpos::Class2Record::new(wpos::ValueRecord::new().with_x_advance(0), wpos::ValueRecord::new());
    let pair = wpos::PairPos::format_2(
        cov(&[1, 2]),
        wl::ClassDef::format_2(vec![wl::ClassRangeRecord::new(g(1), g(2), 1)]),
        wl::ClassDef::format_2(vec![wl::ClassRangeRecord::new(g(3), g(4), 1)]),
        vec![
            wpos::Class1Record::new(vec![zero(), zero()]),
            wpos::Class1Record::new(vec![zero(), wpos::Class2Record::new(wpos::ValueRecord::new().with_x_advance(-60), wpos::ValueRecord::new())]),
        ],
    );
    let flag = wl::LookupFlag::empty();
    if extension {
        wpos::PositionLookup::Extension(wl::Lookup::new(flag, vec![wpos::ExtensionSubtable::Pair(wpos::ExtensionPosFormat1::new(2, pair))]))
    } else {
        wpos::PositionLookup::Pair(wl::Lookup::new(flag, vec![pair]))
    }
}

/// A font whose `kern` feature holds [`kern_lookup`] and whose `mark` feature moves `acute`;
/// `kern_first` puts the kerning lookup first in the lookup list.
fn gpos_font(kern_first: bool, extension: bool) -> SfntFont {
    let single = wpos::PositionLookup::Single(wl::Lookup::new(
        wl::LookupFlag::empty(),
        vec![wpos::SinglePos::format_1(cov(&[5]), wpos::ValueRecord::new().with_x_advance(10))],
    ));
    let kern = kern_lookup(extension);
    let (lookups, k, m) = if kern_first { (vec![kern, single], 0, 1) } else { (vec![single, kern], 1, 0) };
    let features = wl::FeatureList::new(vec![
        wl::FeatureRecord::new(WTag::new(b"kern"), wl::Feature::new(None, vec![k])),
        wl::FeatureRecord::new(WTag::new(b"mark"), wl::Feature::new(None, vec![m])),
    ]);
    let scripts = wl::ScriptList::new(vec![wl::ScriptRecord::new(WTag::new(b"DFLT"), wl::Script::new(Some(wl::LangSys::new(vec![0, 1])), vec![]))]);
    let gpos = wpos::Gpos::new(scripts, features, wl::LookupList::new(lookups));
    let mut f = SfntFont::new(Flavour::TrueType);
    f.insert(*b"maxp", dump_table(&Maxp::new(NAMES.len() as u16)).unwrap());
    f.insert(*b"post", dump_table(&Post::new_v2(NAMES.iter().copied())).unwrap());
    f.insert(*b"GPOS", dump_table(&gpos).unwrap());
    f
}

fn normalised(font: &SfntFont, show_extensions: bool) -> String {
    view(font, &ViewOptions { normalize: true, show_extensions, tables: vec![*b"GPOS"], ..Default::default() }).unwrap()
}

#[test]
fn lookup_order_and_extension_wrapping_do_not_show_unless_asked() {
    let plain = normalised(&gpos_font(true, false), false);
    assert!(plain.contains("  <GPOS>\n") && plain.contains("-60;") && plain.contains("lookup kern_"), "{plain}");
    assert_eq!(normalised(&gpos_font(false, false), false), plain, "the kerning lookup moved in the lookup list");
    assert_eq!(normalised(&gpos_font(true, true), false), plain, "the kerning lookup wrapped in an Extension lookup");
    assert_eq!(normalised(&gpos_font(false, true), false), plain);

    let marked = normalised(&gpos_font(true, true), true);
    assert!(marked.contains(" useExtension {"), "{marked}");
    assert_eq!(marked.replace(" useExtension", ""), plain);
    assert!(!normalised(&gpos_font(true, false), true).contains("useExtension"));
}

#[test]
fn post_extra_names_are_sorted() {
    let lines: Vec<String> = [
        "  <post>",
        "    <formatType value=\"2.0\"/>",
        "    <extraNames>",
        "      <!-- following are the name that are not taken from the standard Mac glyph order -->",
        "      <psName name=\"b.alt\"/>",
        "      <psName name=\"a.alt\"/>",
        "      <psName name=\"a\"/>",
        "    </extraNames>",
        "  </post>",
    ]
    .iter()
    .map(|l| l.to_string())
    .collect();
    let sorted = ttxn::post_lines(lines.clone());
    assert_eq!(sorted.get(4).map(String::as_str), Some("      <psName name=\"a\"/>"), "{sorted:?}");
    assert_eq!(sorted.get(5).map(String::as_str), Some("      <psName name=\"a.alt\"/>"));
    assert_eq!(sorted.get(6).map(String::as_str), Some("      <psName name=\"b.alt\"/>"));
    assert_eq!(sorted.len(), lines.len());
    assert_eq!(sorted.get(3), lines.get(3), "the comment stays first");
    assert_eq!(sorted.last(), lines.last());
}
