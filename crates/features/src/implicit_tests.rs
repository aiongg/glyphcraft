#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use super::*;
use crate::marks::{MarkAnchor, MarkGlyph, MarkInput, MarkLimits, MarkTags, MasterAnchors, generate_marks};
use crate::var_layout::VarMaster;
use write_fonts::types::Tag;

/// A master's name and its anchors.
type MasterAnchors<'a> = (&'a str, &'a [(&'a str, f64, f64)]);

/// A glyph with its anchors per master; a master without an entry has no layer.
fn glyph(name: &str, codepoint: u32, category: (&str, Option<&str>), masters: &[MasterAnchors<'_>]) -> MarkGlyph {
    MarkGlyph {
        name: name.into(),
        codepoints: vec![codepoint],
        category: Some(category.0.into()),
        sub_category: category.1.map(str::to_string),
        opentype_category: None,
        anchors: masters
            .iter()
            .map(|(master, anchors)| MasterAnchors {
                master: (*master).into(),
                anchors: anchors.iter().map(|(n, x, y)| MarkAnchor { name: (*n).into(), x: *x, y: *y }).collect(),
            })
            .collect(),
    }
}

/// An anchor one master lacks keeps the others' variation: the font's other anchors vary over
/// every master, that one over the masters that have it.
#[test]
fn an_anchor_missing_in_one_master_leaves_the_others_varying() {
    let letter = ("Letter", None);
    let mark = ("Mark", Some("Nonspacing"));
    let input = MarkInput {
        glyphs: vec![
            glyph("a", 0x61, letter, &[("m", &[("top", 100.0, 500.0)]), ("b", &[("top", 140.0, 500.0)]), ("w", &[("top", 180.0, 500.0)])]),
            glyph("e", 0x65, letter, &[("m", &[("top", 200.0, 500.0)]), ("b", &[]), ("w", &[("top", 260.0, 500.0)])]),
            glyph("o", 0x6F, letter, &[("m", &[]), ("b", &[("top", 300.0, 500.0)]), ("w", &[])]),
            glyph("acutecomb", 0x301, mark, &[("m", &[("_top", 50.0, 500.0)]), ("b", &[("_top", 50.0, 500.0)]), ("w", &[("_top", 50.0, 500.0)])]),
        ],
        ..Default::default()
    };
    let request = MarkRequest { input: &input, master: "m", tags: MarkTags::default(), limits: MarkLimits::default(), gsub: None };
    let masters = [("m", [0.0, 0.0]), ("b", [1.0, 0.0]), ("w", [0.0, 1.0])];
    let masters = masters.iter().map(|(id, location)| VarMaster { id: (*id).into(), location: location.to_vec() }).collect();
    let layout = VarLayout::new(vec![Tag::new(b"wght"), Tag::new(b"wdth")], masters).unwrap();

    let mut warnings = Vec::new();
    let origin = generate_marks(&request, &mut warnings).unwrap();
    let out = variable_marks(&layout, &origin, &request, &mut warnings).unwrap();
    let GeneratedRules::MarkToBase { bases, .. } = &out.lookups[0].rules else { panic!("{:?}", out.lookups[0].rules) };
    let deltas = |gid: u16| -> Vec<(Tag, i16)> {
        let (_, anchor) = bases.iter().find(|(g, _)| g.to_u16() == gid).unwrap();
        anchor.x.deltas.iter().map(|(region, d)| (region.0[0].axis, *d)).collect()
    };
    let mut a = deltas(0);
    a.sort_unstable();
    assert_eq!(a, [(Tag::new(b"wdth"), 80), (Tag::new(b"wght"), 40)]);
    assert_eq!(deltas(1), [(Tag::new(b"wdth"), 60)]);
    assert!(bases.iter().all(|(g, _)| g.to_u16() != 2), "`o` has no anchor in the origin");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings[0].contains("not in every master") && warnings[1].contains("not in the default master"), "{warnings:?}");
}
