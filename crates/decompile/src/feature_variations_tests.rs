#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableFont, VariableOptions, compile_variable};
use glyphcraft_model::{Axis, AxisRule, Component, Font, Glyph, GlyphTable, Layer, Master, Path, PerAxis, Shape};
use skrifa::raw::tables::gsub::{SingleSubst, SubstitutionSubtables};
use skrifa::raw::tables::layout::Condition;

use super::*;

fn rect(w: f64) -> Shape {
    Shape::Path(Path::rect(0.0, 0.0, w, 700.0))
}

fn layer(master: &str, width: f64, shapes: Vec<Shape>) -> Layer {
    let mut l = Layer::new(master, width);
    l.shapes = shapes;
    l
}

fn glyph(name: &str, unicode: u32, layers: Vec<Layer>) -> Glyph {
    let mut g = Glyph::new(name);
    g.unicodes = vec![unicode];
    g.layers = layers;
    g
}

/// Thin (wght 100) and Black (900): `a` a rectangle 100 or 300 wide, with an alternate layer in
/// each master from wght 600 on (150 or 350 wide); `d` is `a` moved by 0 or 50, so it switches
/// with `a` (as in the variable compile's own tests).
pub(crate) fn with_alternates() -> Font {
    let mut f = Font::new("Var Test");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    let mut a = glyph("a", 0x61, vec![layer("thin", 300.0, vec![rect(100.0)]), layer("black", 500.0, vec![rect(300.0)])]);
    for (master, w, advance) in [("thin", 150.0, 300.0), ("black", 350.0, 500.0)] {
        let mut alt = layer(master, advance, vec![rect(w)]);
        alt.id = format!("{master}-alt");
        alt.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
        a.layers.push(alt);
    }
    let d = glyph(
        "d",
        0x64,
        vec![
            layer("thin", 300.0, vec![Shape::Component(Component::new("a", 0.0, 0.0))]),
            layer("black", 500.0, vec![Shape::Component(Component::new("a", 50.0, 0.0))]),
        ],
    );
    let o = glyph("o", 0x6F, vec![layer("thin", 300.0, vec![rect(200.0)]), layer("black", 700.0, vec![rect(600.0)])]);
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(a), Arc::new(o), Arc::new(d)]);
    f
}

pub(crate) fn build(font: &Font) -> VariableFont {
    compile_variable(font, None, &Options::default(), &VariableOptions::default()).unwrap()
}

/// The single substitutions `GSUB`'s feature variations put in place at normalized `wght`, by
/// name, with the tag of the feature they go under (the variable compile's test helper).
fn variation_subs(v: &VariableFont, wght: f32) -> Vec<(String, String, String)> {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gsub = font.gsub().unwrap();
    let fv = gsub.feature_variations().unwrap().unwrap();
    let names = &v.compiled.glyph_order;
    let mut out = Vec::new();
    for record in fv.feature_variation_records() {
        let holds = match record.condition_set(fv.offset_data()).transpose().unwrap() {
            None => true,
            Some(set) => set.conditions().iter().all(|c| match c.unwrap() {
                Condition::Format1AxisRange(r) => {
                    r.axis_index() == 0 && r.filter_range_min_value().to_f32() <= wght && wght <= r.filter_range_max_value().to_f32()
                }
                _ => false,
            }),
        };
        if !holds {
            continue;
        }
        let subst = record.feature_table_substitution(fv.offset_data()).unwrap().unwrap();
        for s in subst.substitutions() {
            let tag = gsub.feature_list().unwrap().feature_records()[usize::from(s.feature_index())].feature_tag().to_string();
            for index in s.alternate_feature(subst.offset_data()).unwrap().lookup_list_indices() {
                let lookup = gsub.lookup_list().unwrap().lookups().get(usize::from(index.get())).unwrap();
                let SubstitutionSubtables::Single(subtables) = lookup.subtables().unwrap() else { continue };
                let name = |g: u16| names[usize::from(g)].clone();
                for sub in subtables.iter() {
                    match sub.unwrap() {
                        SingleSubst::Format1(sub) => {
                            for gid in sub.coverage().unwrap().iter() {
                                let to = (i32::from(gid.to_u16()) + i32::from(sub.delta_glyph_id())) as u16;
                                out.push((tag.clone(), name(gid.to_u16()), name(to)));
                            }
                        }
                        SingleSubst::Format2(sub) => {
                            for (gid, to) in sub.coverage().unwrap().iter().zip(sub.substitute_glyph_ids()) {
                                out.push((tag.clone(), name(gid.to_u16()), name(to.get().to_u16())));
                            }
                        }
                    }
                }
            }
        }
        // The first record whose conditions hold is the one applied.
        break;
    }
    out
}

/// A plan of records that convert, each with its substitutions and the lookup it adds.
pub(crate) fn plan_of(records: &[((u16, u16), u16)]) -> Alternates {
    let record = |(pair, lookup): &((u16, u16), u16)| Record {
        region: Vec::new(),
        tags: BTreeSet::new(),
        pairs: vec![*pair],
        lookups: BTreeSet::from([*lookup]),
    };
    Alternates { records: records.iter().map(record).collect(), kept_lookups: BTreeSet::new(), total: records.len() }
}

fn alternate_layers<'a>(font: &'a Font, name: &str) -> Vec<&'a Layer> {
    font.glyph(name).unwrap().layers.iter().filter(|l| !l.info.attrs.axis_rules.is_empty()).collect()
}

fn in_master<'a>(layers: &[&'a Layer], master: &str) -> &'a Layer {
    layers.iter().find(|l| l.master == master).copied().unwrap()
}

fn recorded_order(font: &Font) -> Vec<String> {
    let Some(Value::Array(params)) = font.extra.get(Family::Glyphs, "customParameters") else { return Vec::new() };
    params
        .items
        .iter()
        .filter_map(|p| match p {
            Value::Dict(d) if d.get("name").and_then(Value::as_str) == Some("glyphOrder") => d.get("value").cloned(),
            _ => None,
        })
        .flat_map(|v| match v {
            Value::Array(a) => a.items.iter().filter_map(|n| n.as_str().map(str::to_string)).collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn feature_variations_open_as_alternate_layers_and_compile_back_to_the_same_switch() {
    let v = build(&with_alternates());
    let d = crate::decompile(&v.compiled.bytes, None).unwrap();
    let f = &d.font;
    for name in ["a.BRACKET.varAlt01", "d.BRACKET.varAlt01"] {
        assert!(f.glyph(name).is_none(), "{name} is gone");
        assert!(!recorded_order(f).iter().any(|n| n == name), "{name} is out of the glyph order");
    }
    assert!(recorded_order(f).iter().any(|n| n == "a"));

    // `a` has one alternate layer per master with the source's range, and its outline and width.
    let alts = alternate_layers(f, "a");
    assert_eq!(alts.len(), 2, "{:?}", f.glyph("a").unwrap().layers);
    for l in &alts {
        assert_eq!(l.info.attrs.axis_rules, PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]));
    }
    assert_eq!(in_master(&alts, "m01").width, 300.0);
    assert_eq!(in_master(&alts, "m02").width, 500.0);
    let right = |l: &Layer| match l.shapes.first() {
        Some(Shape::Path(p)) => p.nodes.iter().map(|n| n.x).fold(f64::MIN, f64::max),
        other => panic!("a path, not {other:?}"),
    };
    assert_eq!(right(in_master(&alts, "m01")), 150.0);
    assert_eq!(right(in_master(&alts, "m02")), 350.0);

    // `d`'s alternate layers use `a`, which switches with it.
    let d_alts = alternate_layers(f, "d");
    assert_eq!(d_alts.len(), 2);
    for l in &d_alts {
        let components: Vec<&str> = l
            .shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Component(c) => Some(c.glyph.as_str()),
                _ => None,
            })
            .collect();
        assert!(components.iter().all(|c| *c == "a"), "{components:?}");
    }
    assert!(!format!("{:?}", f.features).contains("BRACKET"), "{:?}", f.features);
    assert!(!d.warnings.iter().any(|w| w.contains("feature variations (alternate lookups")), "{:?}", d.warnings);

    // Compiled again, the same glyphs switch at the same place.
    let again = build(f);
    assert!(variation_subs(&again, 0.5).is_empty());
    assert_eq!(variation_subs(&again, 0.625), variation_subs(&v, 0.625));
    assert_eq!(variation_subs(&again, 1.0), variation_subs(&v, 1.0));
    let want = |p: &str| ("rvrn".to_string(), p.to_string(), format!("{p}.BRACKET.varAlt01"));
    assert_eq!(variation_subs(&again, 1.0), vec![want("a"), want("d")]);
}

#[test]
fn an_encoded_substitute_glyph_stays_a_glyph_and_its_record_stays_code() {
    let v = build(&with_alternates());
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let mut d = crate::variable::read_any(&font).unwrap();
    d.font.glyph_mut("a.BRACKET.varAlt01").unwrap().unicodes = vec![0xE000];
    let mut alternates = plan(&font, &d);
    assert!(alternates.is_empty(), "{alternates:?}");
    crate::fea::import(&font, &mut d, &mut alternates, &mut Default::default());
    apply(alternates, &mut d);
    for name in ["a.BRACKET.varAlt01", "d.BRACKET.varAlt01"] {
        assert!(d.font.glyph(name).is_some(), "{name} stays");
    }
    assert!(alternate_layers(&d.font, "a").is_empty());
    assert!(format!("{:?}", d.font.features).contains("BRACKET"), "the substitution stays feature code");
    assert!(d.warnings.iter().any(|w| w.contains("feature variations")), "{:?}", d.warnings);
}

#[test]
fn a_record_whose_substitute_glyph_other_code_names_stays_code() {
    // The plan drops a record whose substitute glyph other code names.
    let mut plan = Alternates {
        records: vec![Record { region: vec![(0.5, 1.0)], tags: BTreeSet::new(), pairs: vec![(1, 2), (3, 4)], lookups: BTreeSet::from([7]) }],
        kept_lookups: BTreeSet::new(),
        total: 2,
    };
    assert!(!plan.complete());
    assert_eq!(plan.lookups(), BTreeSet::from([7]));
    plan.keep(&HashSet::from([4]));
    assert!(plan.is_empty());
    assert!(plan.lookups().is_empty());
    assert!(plan.kept_lookups.contains(&7));
}

#[test]
fn normalized_bounds_map_to_design_coordinates_as_masters_do() {
    assert_eq!(design((100.0, 400.0, 900.0), 0.5), 650.0);
    assert_eq!(design((100.0, 400.0, 900.0), -0.5), 250.0);
    assert_eq!(design((100.0, 400.0, 900.0), 2.0), 900.0);
}

#[test]
fn records_convert_only_when_they_apply_in_one_whole_box() {
    let record = |region: &[(f64, f64)]| Record { region: region.to_vec(), tags: BTreeSet::new(), pairs: vec![(1, 2)], lookups: BTreeSet::from([7]) };
    let holds = |regions: &[&[(f64, f64)]], with: &[usize]| {
        let records: Vec<Record> = regions.iter().map(|r| record(r)).collect();
        is_one_box(&records, &with.iter().copied().collect(), &mut 1_000_000)
    };
    assert!(holds(&[&[(0.5, 1.0)]], &[0]));
    // A range the export cut in two where another range starts.
    assert!(holds(&[&[(0.7, 1.0)], &[(0.5, 0.7)]], &[0, 1]));
    // Two separate ranges, and an L shape on two axes, are no box.
    assert!(!holds(&[&[(-1.0, -0.5)], &[(0.5, 1.0)]], &[0, 1]));
    assert!(!holds(&[&[(0.6, 1.0), (-1.0, 1.0)], &[(0.4, 1.0), (-1.0, -0.5)]], &[0, 1]));
    // An earlier record without the glyph takes its part of the range.
    assert!(!holds(&[&[(0.8, 1.0)], &[(0.5, 1.0)]], &[1]));
    // Everywhere is no range.
    assert!(!holds(&[&[(-1.0, 0.0)], &[(0.0, 1.0)]], &[0, 1]));
    assert!(!is_one_box(&[record(&[(0.5, 1.0)])], &BTreeSet::from([0]), &mut 0), "out of steps");
}

#[test]
fn a_substitution_in_two_separate_regions_is_not_one_box() {
    let record = |region: [(f64, f64); 2], pairs: &[(u16, u16)]| Record {
        region: region.to_vec(),
        tags: BTreeSet::new(),
        pairs: pairs.to_vec(),
        lookups: BTreeSet::from([1]),
    };
    // Heavy, or narrow: an L of two boxes, cut into records as the overlay cuts them.
    let heavy_or_narrow =
        [record([(0.5, 1.0), (-1.0, -0.5)], &[(1, 2)]), record([(0.5, 1.0), (-1.0, 1.0)], &[(1, 2)]), record([(-1.0, 1.0), (-1.0, -0.5)], &[(1, 2)])];
    assert_eq!(outside_one_box(&heavy_or_narrow), HashSet::from([2]));
    // `a` from 0.25 on and `b` from 0.75 on: the overlay's records, each a box again.
    let nested = [record([(0.75, 1.0), (-1.0, 1.0)], &[(1, 2), (3, 4)]), record([(0.25, 0.75), (-1.0, 1.0)], &[(1, 2)])];
    assert_eq!(outside_one_box(&nested), HashSet::new());
    // The first record that applies is the only one: `b` does not switch above 0.75 here.
    let shadowed = [record([(0.75, 1.0), (-1.0, 1.0)], &[(1, 2)]), record([(0.25, 1.0), (-1.0, 1.0)], &[(1, 2), (3, 4)])];
    assert_eq!(outside_one_box(&shadowed), HashSet::from([4]));
}
