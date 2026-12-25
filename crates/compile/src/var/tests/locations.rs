//! Fonts with many intermediate locations: each is drawn from the glyphs with a source there and
//! what they are built from.

use glyphcraft_interp::{GlyphSources, Location, Source as LayerSource};
use glyphcraft_model::plist::{Array, Str, Value};
use glyphcraft_model::{Family, PerAxis, SourceFormat};

use super::*;
use crate::var::interpolatable::{compile_masters, master_sources};
use crate::var::reduce::{MAX_INTERMEDIATE_LOCATIONS, Reducer, WHOLE, places};

fn brace(id: &str, wght: f64, width: f64, shapes: Vec<Shape>) -> Layer {
    let mut l = layer("thin", width, shapes);
    l.id = id.into();
    l.info.attrs.coordinates = PerAxis::as_read(vec![Some(wght)]);
    l
}

fn add(f: &mut Font, glyphs: Vec<Glyph>) {
    let all = f.glyphs.iter().cloned().chain(glyphs.into_iter().map(Arc::new)).collect();
    f.glyphs = GlyphTable::from_glyphs(all);
}

fn rename(f: &mut Font, lines: &[&str]) {
    let items = lines.iter().map(|l| Value::String(Str::new(l.to_string()))).collect();
    Arc::make_mut(&mut f.info).params.0.push(Param::new("Rename Glyphs", Value::Array(Array { items, ..Default::default() })));
}

/// Runs `build` with every glyph drawn at every location.
fn whole<T>(build: impl FnOnce() -> T) -> T {
    WHOLE.set(true);
    let out = build();
    WHOLE.set(false);
    out
}

/// [`two_masters`] with layers at 500 (`b`), 300 (`o`) and 700 (`hidden`, which does not export), and
/// - `mixed`: `b` and a contour, so it is drawn as contours; `outer`: `mixed` and a contour;
/// - `inlined`: `hidden`, whose place it takes;
/// - `swap`, which trades names with `b` when the font is exported.
fn three_locations() -> Font {
    let mut f = two_masters();
    {
        let mut o = f.glyph_mut("o").unwrap();
        o.layers.push(brace("o-300", 300.0, 420.0, vec![bowl(350.0)]));
    }
    let comp = |base: &str, x: f64| Shape::Component(Component::new(base, x, 0.0));
    let both = |shapes: &dyn Fn(f64) -> Vec<Shape>| vec![layer("thin", 300.0, shapes(0.0)), layer("black", 500.0, shapes(40.0))];
    let mut hidden = glyph("hidden", 0, both(&|x| vec![rect(50.0 + x)]));
    hidden.unicodes.clear();
    hidden.export = false;
    hidden.layers.push(brace("hidden-700", 700.0, 400.0, vec![rect(55.0)]));
    add(
        &mut f,
        vec![
            hidden,
            glyph("mixed", 0x66, both(&|x| vec![rect(10.0), comp("b", x)])),
            glyph("outer", 0x67, both(&|x| vec![rect(20.0), comp("mixed", x)])),
            glyph("inlined", 0x68, both(&|x| vec![comp("hidden", x)])),
            glyph("swap", 0x69, both(&|x| vec![rect(70.0 + x)])),
        ],
    );
    f
}

#[test]
fn a_hundred_glyphs_with_a_layer_at_a_place_of_their_own_each_build() {
    let mut f = two_masters();
    let name = |i: usize| format!("g{i}");
    // Not on the line from 100 to 400 between the masters, but for one in the middle.
    let width = |i: usize| 200.0 + i as f64;
    let glyphs = (0..100)
        .map(|i| {
            let mut g = glyph(&name(i), 0x4E00 + i as u32, vec![layer("thin", 300.0, vec![rect(100.0)]), layer("black", 500.0, vec![rect(400.0)])]);
            g.layers.push(brace("own", 110.0 + 7.0 * i as f64, 350.0, vec![rect(width(i))]));
            g
        })
        .collect();
    add(&mut f, glyphs);
    let v = build(&f, None);
    for i in [0, 1, 50, 99] {
        let ((.., right, _), advance) = at(&v, &name(i), &[("wght", 110.0 + 7.0 * i as f32)]);
        assert!((f64::from(right) - width(i)).abs() < 0.6 && (advance - 350.0).abs() < 0.6, "{}: {right}, {advance}", name(i));
    }
    // A glyph without a layer moves in a straight line.
    assert_eq!(at(&v, "a", &[("wght", 500.0)]).0.2, 200.0);
}

#[test]
fn fonts_are_the_same_as_when_every_glyph_is_drawn_at_every_location() {
    let plain = three_locations();
    let mut renamed = three_locations();
    rename(&mut renamed, &["b=swap"]);
    let mut bent = three_locations();
    bent.glyph_mut("a").unwrap().layers[0].shapes = vec![curved(100.0, Some(HoiCurve::Point { x: 450.0, y: -120.0 }))];
    bent.glyph_mut("a").unwrap().layers[1].shapes = vec![curved(300.0, None)];
    for (what, f) in [("plain", &plain), ("renamed", &renamed), ("curved", &bent)] {
        for flavour in [build as fn(&Font, Option<usize>) -> VariableFont, build_cff2] {
            let (reduced, all) = (flavour(f, None), whole(|| flavour(f, None)));
            assert_eq!(reduced.compiled.glyph_order, all.compiled.glyph_order, "{what}");
            assert!(reduced.compiled.bytes == all.compiled.bytes, "{what}");
            assert_eq!(reduced.compiled.warnings, all.compiled.warnings, "{what}");
        }
    }
    for flavour in [Flavour::TrueType, Flavour::Cff] {
        let make = || compile_masters(&plain, flavour, &Options::default()).unwrap();
        let (reduced, all) = (make(), whole(make));
        // Thin, Black, and the places of `o`, `b` and the glyph drawn into `inlined`.
        let listed: Vec<_> = reduced.iter().map(|m| m.source.clone()).collect();
        assert_eq!(listed.len(), 5);
        assert_eq!(listed, master_sources(&plain).unwrap());
        for (a, b) in reduced.iter().zip(&all) {
            assert_eq!(a.source, b.source);
            assert!(a.compiled == b.compiled, "{:?}", a.source);
        }
    }
}

#[test]
fn a_composite_drawn_as_contours_follows_a_layer_two_levels_down() {
    let v = build(&three_locations(), None);
    // `b` is 250 wide at 500 (200 on the line between the masters); each level moves it by 20.
    assert_eq!(at(&v, "mixed", &[("wght", 500.0)]).0.2, 270.0);
    assert_eq!(at(&v, "outer", &[("wght", 500.0)]).0.2, 290.0);
    // `hidden` is 55 wide at 700 (80 on the line), moved by 30.
    assert_eq!(at(&v, "inlined", &[("wght", 700.0)]).0.2, 85.0);
    assert!(!v.compiled.glyph_order.iter().any(|n| n == "hidden"));
}

/// The drawing takes its masters and intermediate layers along to its new name, also to a name no
/// glyph had.
#[test]
fn renamed_glyphs_vary_as_their_drawings_do() {
    let plain = two_masters();
    let mut f = two_masters();
    rename(&mut f, &["b=a", "o=fresh"]);
    for flavour in [build as fn(&Font, Option<usize>) -> VariableFont, build_cff2] {
        let (before, after) = (flavour(&plain, None), flavour(&f, None));
        for (old, new) in [("b", "a"), ("a", "b"), ("o", "fresh"), ("c", "c"), ("d", "d")] {
            for wght in [100.0, 500.0, 900.0] {
                assert_eq!(at(&after, new, &[("wght", wght)]), at(&before, old, &[("wght", wght)]), "{old} as {new} at {wght}");
            }
        }
        let font = FontRef::new(&after.compiled.bytes).unwrap();
        let mapped = font.charmap().map(0x61u32).map(|g| after.compiled.glyph_order[g.to_u32() as usize].as_str());
        assert_eq!(mapped, Some("a"), "the code point stays with the name");
        assert_eq!(after.compiled.warnings.iter().filter(|w| w.contains("fresh")).count(), 1, "{:?}", after.compiled.warnings);
    }
    let fonts = compile_masters(&f, Flavour::TrueType, &Options::default()).unwrap();
    let middle = fonts.iter().find(|m| m.source.intermediate.is_some()).unwrap();
    assert_eq!(middle.compiled.glyph_order, [".notdef", "a"], "the layer of `b` is drawn under its new name");
}

#[test]
fn a_location_keeps_the_glyphs_with_a_source_their_users_and_their_parts() {
    let f = three_locations();
    let mut reducer = Reducer::new(&f);
    let mut kept =
        |names: &[&str]| -> Vec<String> { reducer.reduced(names.iter().copied()).unwrap().glyphs.iter().map(|g| g.name.clone()).collect() };
    assert_eq!(kept(&["b"]), ["b", "mixed", "outer"]);
    assert_eq!(kept(&["a"]), ["a", "c", "d"]);
    assert_eq!(kept(&["outer"]), ["b", "mixed", "outer"], "the parts of a composite, not their other users");
    assert_eq!(kept(&["hidden", "missing"]), ["hidden", "inlined"]);
    // Glyphs that trade names stay together, also through a name no glyph has.
    let mut f = f;
    rename(&mut f, &["hidden=nobody", "nobody=swap"]);
    let kept = Reducer::new(&f).reduced(["swap"].into_iter()).unwrap();
    assert_eq!(kept.glyphs.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["hidden", "inlined", "swap"]);
}

#[test]
fn a_sparse_master_holds_the_composites_drawn_with_a_layer_there() {
    let fonts = compile_masters(&three_locations(), Flavour::TrueType, &Options::default()).unwrap();
    let at = |name: &str| &fonts.iter().find(|f| f.source.intermediate.as_deref() == Some(name)).unwrap().compiled.glyph_order;
    assert_eq!(at("{300}"), &[".notdef", "o"]);
    assert_eq!(at("{500}"), &[".notdef", "b", "mixed", "outer"]);
    assert_eq!(at("{700}"), &[".notdef", "inlined"]);
}

#[test]
fn a_designspaces_own_rules_do_not_swap_the_glyphs_an_intermediate_layer_is_read_from() {
    let mut f = two_masters();
    f.source.format = SourceFormat::Designspace;
    let doc = r#"<designspace format="5.0"><rules><rule name="r"><conditionset>
<condition name="Weight" minimum="400" maximum="600"/></conditionset><sub name="b" with="o"/></rule></rules></designspace>"#;
    Arc::make_mut(&mut f.extra).push(Family::Designspace, "document", Value::String(Str::new(doc.to_string())));
    let v = build(&f, None);
    assert_eq!(at(&v, "b", &[("wght", 500.0)]), ((0.0, 0.0, 250.0, 700.0), 450.0));
}

/// The substitutions of a rule lead to the drawings a static instance has under the same names: they follow renamed glyphs,
/// but one between two glyphs that trade names stays as it is.
#[test]
fn a_designspace_rule_follows_renamed_glyphs_unless_its_two_trade_names() {
    type Subs = &'static [(&'static str, &'static str)];
    let cases: &[(Subs, &[&str], Subs)] = &[
        (&[("b", "o")], &["o=o.heavy"], &[("b", "o.heavy")]),
        (&[("b", "o")], &["o=a"], &[("b", "a")]),
        (&[("b", "o")], &["b=a"], &[("a", "o")]),
        (&[("b", "o")], &["b=o"], &[("b", "o")]),
        // `a` becomes `c`, `b` becomes `a` and `c` becomes `b`.
        (&[("a", "o"), ("b", "o")], &["a=b", "b=c"], &[("a", "o"), ("c", "o")]),
        // One substitution between the two that trade names, and one from a third glyph.
        (&[("a", "o"), ("b", "o")], &["b=o"], &[("a", "b"), ("b", "o")]),
    ];
    for (subs, lines, expected) in cases {
        let subs: String = subs.iter().map(|(name, with)| format!(r#"<sub name="{name}" with="{with}"/>"#)).collect();
        let doc = format!(
            r#"<designspace format="5.0"><rules><rule name="r"><conditionset>
<condition name="Weight" minimum="600"/></conditionset>{subs}</rule></rules></designspace>"#
        );
        let mut f = two_masters();
        f.source.format = SourceFormat::Designspace;
        Arc::make_mut(&mut f.extra).push(Family::Designspace, "document", Value::String(Str::new(doc)));
        rename(&mut f, lines);
        let mut found: Vec<(String, String)> = variation_subs(&build(&f, None), 1.0).into_iter().map(|(_, name, with)| (name, with)).collect();
        found.sort();
        let expected: Vec<(String, String)> = expected.iter().map(|(name, with)| (name.to_string(), with.to_string())).collect();
        assert_eq!(found, expected, "{subs} with {lines:?}");
    }
}

#[test]
fn more_intermediate_locations_than_a_designspace_has_sources_are_refused() {
    let f = two_masters();
    let designspace = glyphcraft_interp::Designspace::new(&f).unwrap();
    let sources = |count: usize| -> Vec<GlyphSources> {
        (0..count)
            .map(|i| GlyphSources {
                glyph: format!("g{i}"),
                main: vec![LayerSource {
                    layer_id: "x".into(),
                    master: "thin".into(),
                    location: Location(vec![100.0 + i as f64 / 2.0]),
                    is_master: false,
                }],
                ..GlyphSources::default()
            })
            .collect()
    };
    assert_eq!(places(&designspace, sources(MAX_INTERMEDIATE_LOCATIONS).iter()).unwrap().len(), MAX_INTERMEDIATE_LOCATIONS);
    let refused = places(&designspace, sources(MAX_INTERMEDIATE_LOCATIONS + 1).iter()).map(|p| p.len()).unwrap_err();
    assert!(refused.to_string().contains("intermediate layer locations"), "{refused}");
    // Glyphs with a layer at one place share it, in glyph order; one beyond the axes is marked.
    let mut shared = sources(2);
    shared[1].main[0].location = Location(vec![1000.0]);
    shared.push(GlyphSources { glyph: "again".into(), ..shared[0].clone() });
    let found = places(&designspace, shared.iter()).unwrap();
    let seen: Vec<(&[String], bool)> = found.iter().map(|p| (p.glyphs.as_slice(), p.inside)).collect();
    assert_eq!(seen, [(&["g0".to_string(), "again".to_string()][..], true), (&["g1".to_string()][..], false)]);
}

/// A variable font that narrows an axis: the font still states the wider range, which the masters
/// left do not reach, and a location is drawn from the variable font's origin all the same.
#[test]
fn a_location_in_a_narrowed_range_is_drawn_from_the_variable_fonts_origin() {
    let axis = |name: &str, tag: &str, minimum: f64, default: f64, maximum: f64| Axis {
        name: name.into(),
        tag: tag.into(),
        range: Some(glyphcraft_model::AxisRange { minimum, default, maximum }),
        ..Axis::default()
    };
    let places = [
        ("regular", 400.0, 75.0, 100.0),
        ("thin", 100.0, 75.0, 60.0),
        ("bold", 900.0, 75.0, 200.0),
        ("middle", 400.0, 90.0, 160.0),
        ("wide", 400.0, 100.0, 300.0),
        ("boldwide", 900.0, 100.0, 400.0),
    ];
    let mut f = two_masters();
    f.axes = vec![axis("Weight", "wght", 100.0, 400.0, 900.0), axis("Width", "wdth", 75.0, 75.0, 100.0)].into();
    let masters = places.iter().map(|&(id, wght, wdth, _)| Master {
        id: id.into(),
        name: id.into(),
        location: PerAxis::as_read(vec![wght, wdth]),
        ..Master::default()
    });
    f.masters = Arc::new(masters.collect());
    let layers = places.iter().map(|&(id, _, _, w)| layer(id, 500.0, vec![rect(w)])).collect();
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph("n", 0x6E, layers))]);
    f.instances = Arc::new(vec![Instance { name: "VF".into(), kind: Some("variable".into()), ..Instance::default() }]);
    let document = "<designspace format=\"5.0\"><axes>\
<axis tag=\"wght\" name=\"Weight\" minimum=\"100\" default=\"400\" maximum=\"900\"/>\
<axis tag=\"wdth\" name=\"Width\" minimum=\"75\" default=\"75\" maximum=\"100\"/></axes>\
<variable-fonts><variable-font name=\"VF\"><axis-subsets>\
<axis-subset name=\"Weight\" userminimum=\"400\"/><axis-subset name=\"Width\"/>\
</axis-subsets></variable-font></variable-fonts></designspace>";
    Arc::make_mut(&mut f.extra).insert(Family::Designspace, "document", Value::String(Str::new(document)));

    let designspace = variable_designspace(&f, Some(0)).unwrap();
    assert_eq!(designspace.origin().unwrap().id, "regular");
    let at = font_at(&f, &designspace, &Location(vec![900.0, 90.0]), &HashSet::new()).unwrap();
    let Some(Shape::Path(path)) = at.glyph("n").unwrap().layers[0].shapes.first() else { panic!("no path") };
    let right = path.nodes.iter().map(|n| n.x).fold(f64::MIN, f64::max);
    // From Regular: Bold's 100 and Middle's 60. From Bold, Middle would have no part here.
    assert!((right - 260.0).abs() < 1e-6, "{right}");
}
