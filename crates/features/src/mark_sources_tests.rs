#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use super::super::{MarkAnchor, MarkGlyph, MarkInput, MarkLimits, MarkTags, MasterAnchors, generate_marks};
use super::*;
use crate::implicit::variable_marks;
use glyphcraft_fea::{GeneratedLookups, GeneratedRules, Metric};
use write_fonts::types::Tag;

const LIGHT: &str = "light";
const BOLD: &str = "bold";
const MIDDLE: &str = "intermediate 0";

type Anchors<'a> = &'a [(&'a str, f64, f64)];

/// Light at 0, Bold at 1 and an intermediate location at 0.5.
fn layout() -> VarLayout {
    let place = |id: &str, at: f64| VarMaster { id: id.into(), location: vec![at] };
    VarLayout::new(vec![Tag::new(b"wght")], vec![place(LIGHT, 0.0), place(BOLD, 1.0)]).unwrap().with_intermediate(vec![place(MIDDLE, 0.5)]).unwrap()
}

fn glyph(name: &str, category: (&str, &str), sources: &[(&str, Anchors)]) -> MarkGlyph {
    let list = |anchors: Anchors| anchors.iter().map(|(n, x, y)| MarkAnchor { name: (*n).into(), x: *x, y: *y }).collect();
    MarkGlyph {
        name: name.into(),
        codepoints: Vec::new(),
        category: Some(category.0.into()),
        sub_category: Some(category.1.into()),
        opentype_category: None,
        anchors: sources.iter().map(|(m, a)| MasterAnchors { master: (*m).into(), anchors: list(a) }).collect(),
    }
}

const LIGATURE: (&str, &str) = ("Letter", "Ligature");
const MARK: (&str, &str) = ("Mark", "Nonspacing");
const LETTER: (&str, &str) = ("Letter", "Lowercase");

fn run(glyphs: Vec<MarkGlyph>) -> (GeneratedLookups, Vec<String>) {
    let input = MarkInput { glyphs, ..MarkInput::default() };
    let req = MarkRequest { input: &input, master: LIGHT, tags: MarkTags::default(), limits: MarkLimits::default(), gsub: None };
    let mut warnings = Vec::new();
    let origin = generate_marks(&req, &mut warnings).unwrap();
    let out = variable_marks(&layout(), &origin, &req, &mut warnings).unwrap();
    (out, warnings)
}

/// `m` at Light, the middle and Bold.
fn along(m: &Metric) -> [f64; 3] {
    [0.0, 0.5, 1.0].map(|at: f64| {
        let scalar = |region: &glyphcraft_fea::Region| -> f64 {
            region
                .0
                .iter()
                .map(|a| {
                    if at == a.peak {
                        1.0
                    } else if at <= a.start || at >= a.end {
                        0.0
                    } else if at < a.peak {
                        (at - a.start) / (a.peak - a.start)
                    } else {
                        (a.end - at) / (a.end - a.peak)
                    }
                })
                .product()
        };
        f64::from(m.default) + m.deltas.iter().map(|(r, d)| scalar(r) * f64::from(*d)).sum::<f64>()
    })
}

#[test]
fn ligature_and_cursive_anchors_vary_over_their_own_glyphs_layers() {
    let (out, warnings) = run(vec![
        glyph(
            "f_i",
            LIGATURE,
            &[
                (LIGHT, &[("top_1", 100.0, 700.0), ("top_2", 300.0, 700.0), ("exit", 400.0, 0.0)]),
                (BOLD, &[("top_1", 140.0, 700.0), ("top_2", 400.0, 720.0), ("exit", 500.0, 0.0)]),
                (MIDDLE, &[("top_2", 390.0, 750.0), ("exit", 410.0, 8.0)]),
            ],
        ),
        glyph("a", LETTER, &[(LIGHT, &[("entry", 0.0, 0.0)]), (BOLD, &[("entry", 20.0, 0.0)])]),
        glyph("acutecomb", MARK, &[(LIGHT, &[("_top", 50.0, 500.0)]), (BOLD, &[("_top", 70.0, 500.0)])]),
    ]);
    assert!(warnings.is_empty(), "{warnings:?}");
    let components = out
        .lookups
        .iter()
        .find_map(|l| if let GeneratedRules::MarkToLigature { ligatures, .. } = &l.rules { Some(&ligatures[0].1) } else { None })
        .expect("a mark-to-ligature lookup");
    let first = components[0].as_ref().unwrap();
    let second = components[1].as_ref().unwrap();
    assert_eq!(along(&first.x), [100.0, 120.0, 140.0], "the layer does not have it");
    assert_eq!((along(&second.x), along(&second.y)), ([300.0, 390.0, 400.0], [700.0, 750.0, 720.0]));
    let cursive: Vec<_> =
        out.lookups.iter().filter_map(|l| if let GeneratedRules::Cursive { glyphs } = &l.rules { Some(glyphs) } else { None }).collect();
    let find = |gid: u16| cursive.iter().copied().flatten().find(|(g, ..)| g.to_u16() == gid).unwrap();
    let exit = find(0).2.as_ref().unwrap();
    assert_eq!((along(&exit.x), along(&exit.y)), ([400.0, 410.0, 500.0], [0.0, 8.0, 0.0]));
    assert_eq!(along(&find(1).1.as_ref().unwrap().x), [0.0, 10.0, 20.0]);
}

#[test]
fn carets_are_matched_by_name_and_keep_the_sources_that_have_them() {
    let (out, warnings) = run(vec![glyph(
        "f_f_i",
        LIGATURE,
        &[
            // In Bold the two carets are the other way round, and the third is missing.
            (LIGHT, &[("caret_2", 400.0, 0.0), ("caret_1", 200.0, 0.0), ("vcaret_1", 0.0, 500.0)]),
            (BOLD, &[("caret_1", 500.0, 0.0), ("caret_2", 440.0, 0.0)]),
            (MIDDLE, &[("caret_1", 300.0, 0.0)]),
        ],
    )]);
    let carets = out.carets.values().next().expect("carets");
    let found: Vec<[f64; 3]> = carets.iter().map(along).collect();
    assert_eq!(found, [[200.0, 300.0, 500.0], [400.0, 420.0, 440.0], [500.0; 3]]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("`vcaret_1` of `f_f_i` (not in master `bold`)"), "{warnings:?}");
}

#[test]
fn an_intermediate_location_at_a_master_gives_only_what_the_master_lacks() {
    let layout = layout().with_intermediate(vec![VarMaster { id: MIDDLE.into(), location: vec![1.0] }]).unwrap();
    let glyphs = vec![glyph(
        "f_i",
        LIGATURE,
        &[
            (LIGHT, &[("caret_1", 100.0, 0.0), ("caret_2", 200.0, 0.0)]),
            (BOLD, &[("caret_1", 140.0, 0.0)]),
            (MIDDLE, &[("caret_1", 180.0, 0.0), ("caret_2", 260.0, 0.0)]),
        ],
    )];
    let input = MarkInput { glyphs, ..MarkInput::default() };
    let req = MarkRequest { input: &input, master: LIGHT, tags: MarkTags::default(), limits: MarkLimits::default(), gsub: None };
    let sources = MarkSources::new(&req, &layout).unwrap();
    let gid = GlyphId16::new(0);
    assert_eq!(sources.values(&(gid, "caret_1".into())), [(0, (100, 0)), (1, (140, 0))]);
    assert_eq!(sources.values(&(gid, "caret_2".into())), [(0, (200, 0)), (1, (260, 0))]);
    // An anchor the origin does not have has no positions.
    assert!(sources.values(&(gid, "top".into())).is_empty());
}

#[test]
fn intermediate_locations_outside_the_axes_are_refused() {
    let at = |location: Vec<f64>| layout().with_intermediate(vec![VarMaster { id: MIDDLE.into(), location }]);
    assert!(at(vec![1.5]).is_err());
    assert!(at(vec![f64::NAN]).is_err());
    assert!(at(vec![0.5, 0.5]).is_err());
}
