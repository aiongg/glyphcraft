//! Feature code in a variable font whose axes are not those of its source: conditions, condition sets and variable values,
//! read back from the font at user values of its own axes.

use glyphcraft_model::plist::{Dict, Number, Str, Value};
use glyphcraft_model::{AxisRange, AxisRule, Family, Snippet};
use skrifa::raw::tables::gpos::{PositionSubtables, SinglePos};
use skrifa::raw::tables::gsub::{SingleSubst, SubstitutionSubtables};
use skrifa::raw::tables::layout::{Condition, DeviceOrVariationIndex};
use skrifa::raw::tables::variations::DeltaSetIndex;
use skrifa::raw::types::{F2Dot14, GlyphId16};

use super::*;

/// The user values, both included, between which something holds; `None` for nowhere.
type Held = Option<(f32, f32)>;

/// The variable font of a source's first setting, on one of its axes.
struct Case<'a> {
    name: &'a str,
    font: Font,
    /// The axes `fvar` has, and the one the user values below are on.
    tags: &'a [&'a str],
    axis: &'a str,
    range: (f32, f32, f32),
    conditions: &'a [(&'a str, Held)],
    sets: &'a [(&'a str, Held)],
    /// The adjustment of `a`, as written, and what it is at user values.
    values: &'a [(&'a str, &'a [(f32, f64)])],
}

fn axis(name: &str, tag: &str, range: Option<(f64, f64, f64)>) -> Axis {
    let range = range.map(|(minimum, default, maximum)| AxisRange { minimum, default, maximum });
    Axis { name: name.into(), tag: tag.into(), range, ..Axis::default() }
}

/// A font with a master at each of `places` (design values), the first the origin, and one variable font setting. `a` is 300
/// wide in the first master and 100 wider in each one after it.
fn design(axes: Vec<Axis>, places: &[&[f64]]) -> Font {
    let mut f = Font::new("Feature Axes");
    f.axes = axes.into();
    let ids: Vec<String> = (1..=places.len()).map(|n| format!("master{n}")).collect();
    let master = |(id, place): (&String, &&[f64])| Master {
        id: id.clone(),
        name: id.clone(),
        location: PerAxis::as_read(place.to_vec()),
        ..Master::default()
    };
    f.masters = Arc::new(ids.iter().zip(places).map(master).collect());
    let drawn = || ids.iter().enumerate().map(|(i, id)| layer(id, 300.0 + 100.0 * i as f64, vec![rect(100.0)])).collect::<Vec<_>>();
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph("a", 0x61, drawn())), Arc::new(glyph("o", 0x6F, drawn()))]);
    f.instances = Arc::new(vec![Instance { name: "VF".into(), kind: Some("variable".into()), ..Instance::default() }]);
    f
}

fn weights(range: Option<(f64, f64, f64)>, places: &[f64]) -> Font {
    let places: Vec<[f64; 1]> = places.iter().map(|v| [*v]).collect();
    design(vec![axis("Weight", "wght", range)], &places.iter().map(|p| p.as_slice()).collect::<Vec<_>>())
}

/// Gives the setting a parameter.
fn with(mut f: Font, name: &str, value: Value) -> Font {
    Arc::make_mut(&mut f.instances)[0].params.0.push(Param::new(name, value));
    f
}

fn without(f: Font, master: &str) -> Font {
    with(f, "Disable Masters", Value::String(master.into()))
}

/// An Axis Mappings value for the weight axis, from (user, design) points.
fn weight_map(points: &[(i64, i64)]) -> Value {
    let mut map = Dict::new();
    for (user, design) in points {
        map.insert(user.to_string(), Value::Number(Number::int(*design)));
    }
    let mut axes = Dict::new();
    axes.insert("wght", Value::Dict(map));
    Value::Dict(axes)
}

/// Gives the setting the part of the design that `subsets` (`<axis-subset …/>` elements) names.
fn part(mut f: Font, subsets: &str) -> Font {
    let axes: String = f
        .axes
        .iter()
        .map(|a| {
            let r = a.range.unwrap();
            format!(r#"<axis tag="{}" name="{}" minimum="{}" default="{}" maximum="{}"/>"#, a.tag, a.name, r.minimum, r.default, r.maximum)
        })
        .collect();
    let document = format!(
        r#"<designspace format="5.0"><axes>{axes}</axes><variable-fonts><variable-font name="VF"><axis-subsets>{subsets}</axis-subsets></variable-font></variable-fonts></designspace>"#
    );
    Arc::make_mut(&mut f.extra).insert(Family::Designspace, "document", Value::String(Str::new(document)));
    f
}

fn prefix(f: &mut Font, code: &str) {
    Arc::make_mut(&mut f.features).prefixes.push(Snippet { name: "Code".into(), code: code.into(), ..Default::default() });
}

fn feature(f: &mut Font, tag: &str, code: &str) {
    Arc::make_mut(&mut f.features).features.push(Snippet { name: tag.into(), code: code.into(), ..Default::default() });
}

fn made(name: &str, f: &Font) -> VariableFont {
    compile_variable(f, Some(0), &Options::default(), &VariableOptions::default()).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn coords(v: &VariableFont, axis: &str, user: f32) -> Vec<F2Dot14> {
    FontRef::new(&v.compiled.bytes).unwrap().axes().location([(axis, user)]).coords().to_vec()
}

/// The single substitutions in place at `at`, each under its feature's tag: those of the features, or where a record's
/// conditions hold, the first such record's.
fn subs(v: &VariableFont, at: &[F2Dot14]) -> Vec<(String, String, String)> {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let Ok(gsub) = font.gsub() else { return Vec::new() };
    let list = gsub.feature_list().unwrap();
    let mut features: Vec<(String, Vec<u16>)> = list
        .feature_records()
        .iter()
        .map(|r| {
            let lookups = r.feature(list.offset_data()).unwrap().lookup_list_indices().iter().map(|i| i.get()).collect();
            (r.feature_tag().to_string(), lookups)
        })
        .collect();
    if let Some(fv) = gsub.feature_variations().transpose().unwrap() {
        let holds = |c: Condition| match c {
            Condition::Format1AxisRange(r) => at
                .get(usize::from(r.axis_index()))
                .is_some_and(|v| (r.filter_range_min_value().to_f32()..=r.filter_range_max_value().to_f32()).contains(&v.to_f32())),
            _ => panic!("not a range of an axis"),
        };
        let record = fv.feature_variation_records().iter().find(|record| match record.condition_set(fv.offset_data()).transpose().unwrap() {
            None => true,
            Some(set) => set.conditions().iter().all(|c| holds(c.unwrap())),
        });
        if let Some(record) = record {
            let subst = record.feature_table_substitution(fv.offset_data()).unwrap().unwrap();
            for s in subst.substitutions() {
                let lookups = s.alternate_feature(subst.offset_data()).unwrap().lookup_list_indices().iter().map(|i| i.get()).collect();
                features[usize::from(s.feature_index())].1 = lookups;
            }
        }
    }
    let name = |g: u16| v.compiled.glyph_order[usize::from(g)].clone();
    let mut out = Vec::new();
    for (tag, lookups) in features {
        for index in lookups {
            let lookup = gsub.lookup_list().unwrap().lookups().get(usize::from(index)).unwrap();
            let SubstitutionSubtables::Single(subtables) = lookup.subtables().unwrap() else { panic!("not a single substitution") };
            for sub in subtables.iter() {
                match sub.unwrap() {
                    SingleSubst::Format1(sub) => {
                        for g in sub.coverage().unwrap().iter() {
                            let to = (i32::from(g.to_u16()) + i32::from(sub.delta_glyph_id())) as u16;
                            out.push((tag.clone(), name(g.to_u16()), name(to)));
                        }
                    }
                    SingleSubst::Format2(sub) => {
                        for (g, to) in sub.coverage().unwrap().iter().zip(sub.substitute_glyph_ids()) {
                            out.push((tag.clone(), name(g.to_u16()), name(to.get().to_u16())));
                        }
                    }
                }
            }
        }
    }
    out
}

fn has(v: &VariableFont, axis: &str, user: f32, tag: &str) -> bool {
    subs(v, &coords(v, axis, user)).contains(&(tag.to_string(), "a".to_string(), "o".to_string()))
}

fn substitution_lookups(v: &VariableFont) -> usize {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    font.gsub().map_or(0, |gsub| gsub.lookup_list().unwrap().lookups().len())
}

/// What the feature `tag` adds to the advance of `a` at `at`.
fn advance(v: &VariableFont, tag: &str, at: &[F2Dot14]) -> f64 {
    adjustment(&v.compiled.bytes, &v.compiled.glyph_order, tag, at)
}

fn adjustment(bytes: &[u8], glyph_order: &[String], tag: &str, at: &[F2Dot14]) -> f64 {
    let font = FontRef::new(bytes).unwrap();
    let a = GlyphId16::new(glyph_order.iter().position(|n| n == "a").unwrap() as u16);
    let gpos = font.gpos().unwrap();
    let list = gpos.feature_list().unwrap();
    let record = list.feature_records().iter().find(|r| r.feature_tag() == tag).unwrap_or_else(|| panic!("no feature {tag}"));
    for index in record.feature(list.offset_data()).unwrap().lookup_list_indices() {
        let lookup = gpos.lookup_list().unwrap().lookups().get(usize::from(index.get())).unwrap();
        let PositionSubtables::Single(subtables) = lookup.subtables().unwrap() else { panic!("not a single adjustment") };
        for sub in subtables.iter() {
            let value = match sub.unwrap() {
                SinglePos::Format1(sub) => sub.coverage().unwrap().get(a).map(|_| sub.value_record()),
                SinglePos::Format2(sub) => sub.coverage().unwrap().get(a).map(|i| sub.value_records().get(usize::from(i)).unwrap()),
            };
            let Some(value) = value else { continue };
            let delta = value.x_advance_device().map_or(0.0, |device| {
                let DeviceOrVariationIndex::VariationIndex(i) = device.unwrap() else { panic!("a device table") };
                let index = DeltaSetIndex { outer: i.delta_set_outer_index(), inner: i.delta_set_inner_index() };
                font.gdef().unwrap().item_var_store().unwrap().unwrap().compute_delta(index, at).unwrap().to_f64()
            });
            return f64::from(value.x_advance().unwrap_or(0)) + delta;
        }
    }
    panic!("{tag} does not adjust `a`");
}

/// The ends and the default of the range, and both sides of each limit of `held`.
fn users((minimum, default, maximum): (f32, f32, f32), held: Held) -> Vec<f32> {
    let limits = held.into_iter().flat_map(|(from, to)| [from - 1.0, from + 1.0, to - 1.0, to + 1.0]);
    [minimum, default, maximum].into_iter().chain(limits).filter(|user| (minimum..=maximum).contains(user)).collect()
}

fn check(case: &Case) {
    let Case { name, axis, range, .. } = case;
    let holds = |held: Held, user: f32| held.is_some_and(|(from, to)| (from..=to).contains(&user));

    let mut f = case.font.clone();
    for (i, (condition, _)) in case.conditions.iter().enumerate() {
        feature(&mut f, &format!("ss{:02}", i + 1), &format!("condition {condition};\nsub a by o;"));
    }
    for (i, (value, _)) in case.values.iter().enumerate() {
        feature(&mut f, &format!("va{:02}", i + 1), &format!("pos a {value};"));
    }
    let v = made(name, &f);
    let axes = FontRef::new(&v.compiled.bytes).unwrap().axes();
    let tags: Vec<String> = axes.iter().map(|a| a.tag().to_string()).collect();
    assert_eq!(tags, case.tags, "{name}");
    let own = axes.iter().find(|a| a.tag() == *axis).unwrap();
    assert_eq!((own.min_value(), own.default_value(), own.max_value()), *range, "{name}");
    for (i, (condition, held)) in case.conditions.iter().enumerate() {
        for user in users(*range, *held) {
            assert_eq!(has(&v, axis, user, &format!("ss{:02}", i + 1)), holds(*held, user), "{name}: condition {condition} at {user}");
        }
    }
    for (i, (value, points)) in case.values.iter().enumerate() {
        for (user, expected) in *points {
            let found = advance(&v, &format!("va{:02}", i + 1), &coords(&v, axis, *user));
            assert!((found - expected).abs() <= 0.5, "{name}: {value} at {user}: {found}, not {expected}");
        }
    }

    for (set, held) in case.sets {
        let mut f = case.font.clone();
        prefix(&mut f, &format!("conditionset part {{ {set}; }} part;\nvariation ss20 part {{ sub a by o; }} ss20;"));
        let v = made(name, &f);
        for user in users(*range, *held) {
            assert_eq!(has(&v, axis, user, "ss20"), holds(*held, user), "{name}: conditionset {set} at {user}");
        }
        assert_eq!(substitution_lookups(&v), usize::from(held.is_some()), "{name}: the lookups of conditionset {set}");
    }
}

const WHOLE: (f64, f64, f64) = (100.0, 100.0, 900.0);
const LINEAR: &str = "(wght=100:10 wght=900:90)";

#[test]
fn feature_code_goes_by_the_axes_of_the_exported_font() {
    // A master at the second place of a virtual master's axis, drawn by a layer of its own.
    let mut tall = design(vec![axis("Weight", "wght", None), axis("Cap", "CPHT", Some((700.0, 700.0, 750.0)))], &[&[100.0, 700.0], &[900.0, 700.0]]);
    let entry = glyphcraft_interp::params::VirtualMasterEntry { coordinates: vec![("Cap".into(), 800.0)] };
    let params = glyphcraft_interp::params::set_virtual_masters(&tall.info.params, &[entry]).unwrap();
    Arc::make_mut(&mut tall.info).params = params;
    {
        let mut a = tall.glyph_mut("a").unwrap();
        let mut layer = a.layers[0].clone();
        layer.id = "tall".into();
        layer.info.attrs.coordinates = PerAxis::as_read(vec![Some(100.0), Some(800.0)]);
        a.layers.push(layer);
    }

    let widths = [&[100.0, 100.0][..], &[900.0, 100.0], &[100.0, 50.0], &[900.0, 50.0]];
    let two_axes = || vec![axis("Weight", "wght", Some(WHOLE)), axis("Width", "wdth", Some((50.0, 100.0, 100.0)))];
    let mut discrete = two_axes();
    discrete[1].values = vec![100.0, 50.0];
    let by_width = "(wght=100,wdth=100:10 wght=900,wdth=100:90 wght=100,wdth=50:0)";

    let mut falling = weights(Some((100.0, 100.0, 600.0)), &[900.0, 400.0, 100.0]);
    Arc::make_mut(&mut falling.info).params.set("Axis Mappings", weight_map(&[(100, 900), (600, 400), (900, 100)]));
    let mut flat = weights(Some((100.0, 100.0, 500.0)), &[20.0, 60.0, 100.0]);
    Arc::make_mut(&mut flat.info).params.set("Axis Mappings", weight_map(&[(100, 20), (300, 60), (500, 60), (700, 100)]));
    let inside = weights(Some((100.0, 400.0, 900.0)), &[400.0, 100.0, 900.0]);

    let cases = [
        Case {
            name: "1: the origin master disabled",
            font: without(weights(None, &[100.0, 400.0, 900.0]), "master1"),
            tags: &["wght"],
            axis: "wght",
            range: (400.0, 400.0, 900.0),
            conditions: &[("600 < wght", Some((600.0, 900.0))), ("200 < wght", Some((400.0, 900.0))), ("wght < 300", None)],
            sets: &[("wght 300 600", Some((400.0, 600.0))), ("wght 100 300", None), ("wght 100 900", Some((400.0, 900.0)))],
            values: &[
                (LINEAR, &[(400.0, 40.0), (650.0, 65.0), (900.0, 90.0)]),
                // The value in front is that of the font's own default.
                ("10 (wght:900) 90", &[(400.0, 10.0), (650.0, 50.0), (900.0, 90.0)]),
                ("(10 wght=900:90)", &[(400.0, 10.0), (650.0, 50.0), (900.0, 90.0)]),
            ],
        },
        Case {
            name: "2: a disabled master in tokens",
            font: without(weights(None, &[100.0, 400.0, 900.0]), "master3"),
            tags: &["wght"],
            axis: "wght",
            range: (100.0, 100.0, 400.0),
            conditions: &[("250 < wght", Some((250.0, 400.0)))],
            sets: &[],
            values: &[("${a:width}", &[(100.0, 300.0), (250.0, 350.0), (400.0, 400.0)])],
        },
        Case {
            name: "3: an axis only disabled masters use",
            font: without(design(vec![axis("Weight", "wght", None), axis("Width", "wdth", None)], &widths[..3]), "master3"),
            tags: &["wght"],
            axis: "wght",
            range: (100.0, 100.0, 900.0),
            conditions: &[
                ("wdth < 80", None),
                ("80 < wdth", Some((100.0, 900.0))),
                ("500 < wght, 80 < wdth", Some((500.0, 900.0))),
                ("500 < wght, wdth < 80", None),
            ],
            sets: &[("wdth 80 100", Some((100.0, 900.0))), ("wdth 50 80", None), ("wdth 80 100; wght 500 900", Some((500.0, 900.0)))],
            values: &[(by_width, &[(100.0, 10.0), (500.0, 50.0), (900.0, 90.0)])],
        },
        Case {
            name: "4: a virtual master outside of the stated range",
            font: tall,
            tags: &["wght", "CPHT"],
            axis: "CPHT",
            range: (700.0, 700.0, 800.0),
            conditions: &[("780 < CPHT", Some((780.0, 800.0)))],
            sets: &[("CPHT 760 800", Some((760.0, 800.0)))],
            values: &[("(CPHT=700:10 CPHT=800:90)", &[(700.0, 10.0), (750.0, 50.0), (800.0, 90.0)])],
        },
        Case {
            name: "5: Axis Mappings of the setting",
            font: with(weights(None, &[100.0, 900.0]), "Axis Mappings", weight_map(&[(200, 100), (1000, 900)])),
            tags: &["wght"],
            axis: "wght",
            range: (200.0, 200.0, 1000.0),
            conditions: &[("500 < wght", Some((600.0, 1000.0)))],
            sets: &[("wght 600 1000", Some((600.0, 1000.0)))],
            values: &[("(wght=200:10 wght=1000:90)", &[(200.0, 10.0), (600.0, 50.0), (1000.0, 90.0)])],
        },
        Case {
            name: "6: the lower part of an axis",
            font: part(weights(Some(WHOLE), &[100.0, 400.0, 900.0]), r#"<axis-subset name="Weight" usermaximum="400"/>"#),
            tags: &["wght"],
            axis: "wght",
            range: (100.0, 100.0, 400.0),
            conditions: &[("250 < wght", Some((250.0, 400.0))), ("500 < wght", None), ("wght < 500", Some((100.0, 400.0)))],
            sets: &[("wght 300 900", Some((300.0, 400.0))), ("wght 500 900", None), ("wght 100 500", Some((100.0, 400.0)))],
            values: &[
                (LINEAR, &[(100.0, 10.0), (250.0, 25.0), (400.0, 40.0)]),
                // The slope changes at 300 and at 600.
                ("(10 wght=300:70 wght=600:10)", &[(100.0, 10.0), (200.0, 40.0), (300.0, 70.0), (400.0, 50.0)]),
                ("(<0 0 10 0> wght=900:<0 0 90 0>)", &[(100.0, 10.0), (400.0, 40.0)]),
            ],
        },
        Case {
            name: "6: the upper part of an axis, without its default",
            font: part(weights(Some(WHOLE), &[100.0, 400.0, 900.0]), r#"<axis-subset name="Weight" userminimum="400"/>"#),
            tags: &["wght"],
            axis: "wght",
            range: (400.0, 400.0, 900.0),
            conditions: &[("600 < wght", Some((600.0, 900.0)))],
            sets: &[("wght 300 600", Some((400.0, 600.0))), ("wght 100 300", None)],
            values: &[(LINEAR, &[(400.0, 40.0), (650.0, 65.0), (900.0, 90.0)])],
        },
        Case {
            name: "6: a part that ends at a default inside the axis",
            font: part(inside, r#"<axis-subset name="Weight" usermaximum="400"/>"#),
            tags: &["wght"],
            axis: "wght",
            range: (100.0, 400.0, 400.0),
            conditions: &[("wght < 250", Some((100.0, 250.0))), ("400 < wght", Some((400.0, 400.0)))],
            sets: &[("wght 250 900", Some((250.0, 400.0)))],
            values: &[("(20 wght=100:10 wght=900:90)", &[(100.0, 10.0), (250.0, 15.0), (400.0, 20.0)])],
        },
        Case {
            name: "6: an axis pinned away from its default",
            font: part(design(two_axes(), &widths), r#"<axis-subset name="Weight"/><axis-subset name="Width" uservalue="50"/>"#),
            tags: &["wght"],
            axis: "wght",
            range: (100.0, 100.0, 900.0),
            conditions: &[("wdth < 80", Some((100.0, 900.0))), ("80 < wdth", None)],
            sets: &[("wdth 50 80", Some((100.0, 900.0))), ("wdth 80 100", None)],
            values: &[(by_width, &[(100.0, 0.0), (500.0, 40.0), (900.0, 80.0)]), ("${a:width}", &[(100.0, 500.0), (900.0, 600.0)])],
        },
        Case {
            name: "6: a discrete axis",
            font: design(discrete, &widths),
            tags: &["wght"],
            axis: "wght",
            range: (100.0, 100.0, 900.0),
            conditions: &[("wdth < 80", None), ("80 < wdth", Some((100.0, 900.0)))],
            sets: &[],
            values: &[(by_width, &[(100.0, 10.0), (500.0, 50.0), (900.0, 90.0)])],
        },
        Case {
            name: "7: no range, no map, the outer master disabled",
            font: without(weights(None, &[100.0, 900.0, 400.0]), "master2"),
            tags: &["wght"],
            axis: "wght",
            range: (100.0, 100.0, 400.0),
            conditions: &[("300 < wght", Some((300.0, 400.0))), ("500 < wght", None)],
            sets: &[("wght 300 900", Some((300.0, 400.0)))],
            values: &[
                (LINEAR, &[(100.0, 10.0), (250.0, 25.0), (400.0, 40.0)]),
                // The third master's width.
                ("${a:width}", &[(100.0, 300.0), (400.0, 500.0)]),
            ],
        },
        Case {
            name: "a part of a falling axis map",
            font: without(falling, "master3"),
            tags: &["wght"],
            axis: "wght",
            range: (100.0, 100.0, 600.0),
            conditions: &[("wght < 700", Some((300.0, 600.0))), ("700 < wght", Some((100.0, 300.0))), ("wght < 200", None)],
            sets: &[("wght 300 900", Some((300.0, 600.0))), ("wght 700 900", None)],
            values: &[("(wght=900d:10 wght=100d:90)", &[(100.0, 10.0), (300.0, 30.0), (600.0, 60.0)])],
        },
        Case {
            // The user values from 300 to 500 are one place of the font.
            name: "a part that ends in a flat piece of the axis map",
            font: without(flat, "master3"),
            tags: &["wght"],
            axis: "wght",
            range: (100.0, 100.0, 500.0),
            conditions: &[("60 < wght", Some((300.0, 500.0)))],
            sets: &[("wght 400 700", Some((300.0, 500.0)))],
            values: &[("(wght=100:10 wght=700:90)", &[(100.0, 10.0), (300.0, 50.0), (500.0, 50.0)])],
        },
    ];
    for case in &cases {
        check(case);
    }
}

/// The bounds of a disabled master, which may lie outside of the font's axis, are not in the font.
#[test]
fn optical_bounds_are_those_of_the_masters_the_font_has() {
    let mut f = without(weights(None, &[100.0, 400.0, 900.0]), "master3");
    for (master, left) in Arc::make_mut(&mut f.masters).iter_mut().zip([20, 30, 50]) {
        let mut offset = Dict::new();
        offset.insert("left", Value::Number(Number::int(left)));
        offset.insert("right", Value::Number(Number::int(0)));
        master.params.set("opticalOffset", Value::Dict(offset));
    }
    let v = made("bounds", &f);
    for (user, expected) in [(100.0, -20.0), (250.0, -25.0), (400.0, -30.0)] {
        let found = advance(&v, "lfbd", &coords(&v, "wght", user));
        assert!((found - expected).abs() <= 0.5, "at {user}: {found}, not {expected}");
    }
}

fn lower_part() -> Font {
    part(weights(Some(WHOLE), &[100.0, 400.0, 900.0]), r#"<axis-subset name="Weight" usermaximum="400"/>"#)
}

/// A lookup in a block that holds nowhere in the font stays where a feature names it.
#[test]
fn a_lookup_of_a_left_out_block_stays_for_the_feature_that_names_it() {
    let mut f = lower_part();
    prefix(
        &mut f,
        "conditionset part { wght 500 900; } part;\nvariation ss20 part { lookup swap { sub a by o; } swap; } ss20;\n\
         feature ss19 { lookup swap; } ss19;",
    );
    feature(&mut f, "ss18", "condition 500 < wght;\nlookup turn { sub a by o; } turn;");
    feature(&mut f, "ss17", "lookup turn;");
    let v = made("lookup", &f);
    for user in [100.0, 250.0, 400.0] {
        let held = ["ss17", "ss18", "ss19", "ss20"].map(|tag| has(&v, "wght", user, tag));
        assert_eq!(held, [true, false, true, false], "at {user}");
    }
}

/// Two sets that differ only beyond the font's range: the one used first holds, as it does in the whole design.
#[test]
fn of_two_sets_that_are_one_in_the_font_the_first_used_holds() {
    let mut f = lower_part();
    prefix(
        &mut f,
        "conditionset wide { wght 300 900; } wide;\nconditionset narrow { wght 300 500; } narrow;\n\
         variation ss20 narrow { sub a by o; } ss20;\nvariation ss20 wide { sub o by a; } ss20;",
    );
    let v = made("two sets", &f);
    let found = |user: f32| subs(&v, &coords(&v, "wght", user));
    assert!(found(200.0).is_empty());
    assert_eq!(found(350.0), [("ss20".to_string(), "a".to_string(), "o".to_string())]);
}

/// A value outside of rules is cut to the font's axis like one in a rule.
#[test]
fn a_value_in_a_table_block_is_taken_over_the_part_of_the_axis() {
    let mut f = lower_part();
    prefix(&mut f, "table hhea { CaretOffset (0 wght=900:-80); } hhea;");
    let v = made("hhea", &f);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    assert_eq!(font.hhea().unwrap().caret_offset(), 0);
    let mvar = font.mvar().unwrap();
    let record = mvar.value_records().iter().find(|r| r.value_tag() == "hcof").unwrap();
    let index = DeltaSetIndex { outer: record.delta_set_outer_index(), inner: record.delta_set_inner_index() };
    let delta = |user: f32| mvar.item_variation_store().unwrap().unwrap().compute_delta(index, &coords(&v, "wght", user)).unwrap().to_f64().round();
    assert_eq!([100.0, 250.0, 400.0].map(delta), [0.0, -15.0, -30.0]);
}

/// A `variation` block takes the definition of its set that stands ahead of it, not a later one of the same name.
#[test]
fn a_condition_set_defined_twice_is_cut_for_each_block() {
    let mut f = lower_part();
    prefix(
        &mut f,
        "conditionset part { wght 100 300; } part;\nvariation ss20 part { sub a by o; } ss20;\n\
         conditionset part { wght 500 900; } part;\nvariation ss19 part { sub a by o; } ss19;",
    );
    let v = made("defined twice", &f);
    for (user, held) in [(100.0, true), (250.0, true), (350.0, false), (400.0, false)] {
        assert_eq!(["ss19", "ss20"].map(|tag| has(&v, "wght", user, tag)), [false, held], "at {user}");
    }
}

/// A lookup of a condition that holds nowhere keeps the flags in force where it is defined.
#[test]
fn a_lookup_of_a_left_out_condition_keeps_its_flags() {
    let mut f = lower_part();
    feature(&mut f, "ss18", "lookupflag IgnoreMarks;\ncondition 500 < wght;\nlookup turn { sub a by o; } turn;");
    feature(&mut f, "ss17", "lookup turn;");
    let v = made("flags", &f);
    assert!(has(&v, "wght", 250.0, "ss17"));
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let lookups = font.gsub().unwrap().lookup_list().unwrap().lookups();
    assert_eq!(lookups.iter().map(|l| l.unwrap().lookup_flag().to_bits()).collect::<Vec<_>>(), [0x0008]);
}

/// A condition that holds nowhere can name a lookup of one ahead of it, and one behind it can name its own.
#[test]
fn a_left_out_condition_stands_between_those_around_it() {
    let mut f = lower_part();
    let left_out =
        "condition 200 < wght;\nlookup first { sub a by o; } first;\ncondition 500 < wght;\nlookup first;\nlookup second { sub o by a; } second;";
    feature(&mut f, "ss18", left_out);
    let v = made("names one ahead", &f);
    assert!(has(&v, "wght", 350.0, "ss18") && !has(&v, "wght", 150.0, "ss18"));

    let mut f = lower_part();
    feature(&mut f, "ss18", &format!("{left_out}\ncondition 300 < wght;\nlookup second;"));
    let v = made("named by one behind", &f);
    let found = |user: f32| subs(&v, &coords(&v, "wght", user)).into_iter().map(|(_, from, _)| from).collect::<Vec<_>>();
    assert!(found(150.0).is_empty());
    assert_eq!(found(250.0), ["a"]);
    assert_eq!(found(350.0), ["a", "o"]);
}

/// A font without one of the inner masters has the axes of its design, so its code is that of the whole design.
#[test]
fn a_disabled_inner_master_makes_no_part_of_a_design() {
    let f = without(weights(None, &[100.0, 400.0, 900.0]), "master2");
    let designspace = glyphcraft_interp::Designspace::for_setting(&f, 0).unwrap();
    assert_eq!(FeatureAxes::of_design(&f, &designspace).unwrap().part, None);
}

/// A static font has the values the variable font shows at its place. The origin is the first master, also where another
/// one is called Regular, and the places are those of the axis map.
#[test]
fn a_static_font_has_the_values_of_the_variable_font_at_its_place() {
    let mut f = weights(None, &[200.0, 400.0, 710.0]);
    for (master, name) in Arc::make_mut(&mut f.masters).iter_mut().zip(["Light", "Regular", "Bold"]) {
        master.name = name.into();
    }
    let map = weight_map(&[(200, 200), (400, 400), (500, 560), (700, 710)]);
    Arc::make_mut(&mut f.info).params.0.push(Param::new("Axis Mappings", map));
    let tags = ["va01", "va02", "va03"];
    for (tag, code) in tags.iter().zip(["pos a 10 (wght:710) 100;", "pos a (10 wght=500:60 wght=700:100);", "pos a 10 (wght:400) 30 (wght:710) 100;"])
    {
        feature(&mut f, tag, code);
    }
    let v = made("the variable font", &f);
    // (design, user); the last one lies beyond the end of the axis.
    let places = [(200.0, 200.0), (300.0, 300.0), (400.0, 400.0), (560.0, 500.0), (635.0, 600.0), (710.0, 700.0), (760.0, 700.0)];
    for (design, _) in places {
        let location = PerAxis::as_read(vec![design]);
        Arc::make_mut(&mut f.instances).push(Instance { name: format!("At {design}"), location, ..Instance::default() });
    }
    for (index, (design, user)) in places.into_iter().enumerate() {
        let made = crate::compile(&f, &crate::Target::Instance(index + 1), crate::Flavour::TrueType, &Options::default()).unwrap();
        for tag in tags {
            let (found, expected) = (adjustment(&made.bytes, &made.glyph_order, tag, &[]), advance(&v, tag, &coords(&v, "wght", user)));
            assert!((found - expected).abs() <= 1.0, "{tag} at {design}: {found}, not {expected}");
        }
    }
}

/// Axes on which a value varies apart from each other do not multiply its locations.
#[test]
fn a_value_on_many_axes_can_be_cut_to_a_part() {
    const AXES: usize = 11;
    let axes = (0..AXES).map(|i| axis(&format!("Axis {i}"), &format!("AX{i:02}"), Some(WHOLE))).collect();
    let place = |on: usize, at: f64| (0..AXES).map(|i| if i == on { at } else { 100.0 }).collect::<Vec<f64>>();
    let mut places = vec![place(0, 100.0), place(0, 400.0)];
    places.extend((0..AXES).map(|i| place(i, 900.0)));
    let whole: String = (1..AXES).map(|i| format!(r#"<axis-subset name="Axis {i}"/>"#)).collect();
    let mut f = part(
        design(axes, &places.iter().map(|p| p.as_slice()).collect::<Vec<_>>()),
        &format!(r#"<axis-subset name="Axis 0" usermaximum="400"/>{whole}"#),
    );
    let ends: String = (1..AXES).map(|i| format!(" AX{i:02}=900:20")).collect();
    feature(&mut f, "va01", &format!("pos a (10 AX00=900:90{ends});"));
    let v = made("many axes", &f);
    for (axis, user, expected) in [("AX00", 100.0, 10.0), ("AX00", 400.0, 40.0), ("AX01", 500.0, 15.0), ("AX10", 900.0, 20.0)] {
        let found = advance(&v, "va01", &coords(&v, axis, user));
        assert!((found - expected).abs() <= 0.5, "{axis} at {user}: {found}, not {expected}");
    }
}

/// A designspace with a substitution rule of its own beside alternate layers opens with both, and
/// exports as it did; a glyph whose bracket glyph another rule names stays with its rules.
#[test]
fn a_designspace_with_rules_of_its_own_opens_its_alternate_layers_again() {
    use glyphcraft_io_ufo::designspace::{read, write};

    let mut f = weights(None, &[400.0, 900.0]);
    let drawn = |w: f64| vec![layer("master1", w, vec![rect(100.0)]), layer("master2", w + 100.0, vec![rect(100.0)])];
    f.glyphs = GlyphTable::from_glyphs(
        [("a", 0x61), ("e", 0x65), ("o", 0x6F), ("x", 0x78), ("a.1", 0xE000)].map(|(n, u)| Arc::new(glyph(n, u, drawn(300.0)))).to_vec(),
    );
    let own = "<rules>\n    <rule name=\"currency\">\n      <conditionset>\n        \
               <condition name=\"Weight\" minimum=\"700\" maximum=\"900\"/>\n      </conditionset>\n      \
               <sub name=\"a\" with=\"a.1\"/>\n    </rule>\n  </rules>\n  <sources>";
    let plain = write(&f).unwrap();
    let mut font = read(&plain.document.replace("<sources>", own), &plain.ufos).unwrap();
    for (name, min, max) in [("a", Some(600.0), None), ("e", Some(600.0), None), ("o", None, Some(500.0))] {
        let rules = font.axes.at([AxisRule { min, max }]);
        let mut alternate = layer("alternate", 700.0, vec![rect(50.0)]);
        alternate.master = "master1".into();
        alternate.info.name = Some(format!("{name} alternate"));
        alternate.info.attrs.axis_rules = rules;
        let mut g = font.glyph_mut(name).unwrap();
        g.layers.push(alternate);
        g.info.last_change = Some("2026-01-02 03:04:05 +0000".into());
    }
    let alternates = |f: &Font, name: &str| f.glyph(name).unwrap().layers.iter().filter(|l| !l.info.attrs.axis_rules.is_empty()).count();
    let exported = |f: &Font| {
        let v = made("rules", f);
        [420.0, 650.0, 800.0].map(|at| {
            let mut s = subs(&v, &coords(&v, "wght", at));
            s.sort();
            s
        })
    };
    let before = exported(&font);
    assert!(before.iter().all(|s| !s.is_empty()), "{before:?}");

    let out = write(&font).unwrap();
    let back = read(&out.document, &out.ufos).unwrap();
    assert_eq!(["a", "e", "o"].map(|n| alternates(&back, n)), [1, 1, 1], "{}", out.document);
    assert!(back.glyphs.iter().all(|g| !g.name.contains(".BRACKET.")));
    assert_eq!(exported(&back), before);
    let again = write(&back).unwrap();
    assert_eq!(again.document, out.document);
    // Saved again, the stand-ins lose the date; such files open alike.
    let third = read(&again.document, &again.ufos).unwrap();
    assert_eq!(exported(&third), before);
    assert!(write(&third).unwrap().ufos == again.ufos);

    // A rule of another's that names the bracket glyph of `o`: `o` keeps it, the others do not.
    let mine = "<rule name=\"mine\">\n      <conditionset>\n        <condition name=\"Weight\" minimum=\"400\" maximum=\"450\"/>\n      \
                </conditionset>\n      <sub name=\"x\" with=\"o.BRACKET.varAlt01\"/>\n    </rule>\n  </rules>";
    let named = out.document.replace("</rules>", mine);
    let mut held = read(&named, &out.ufos).unwrap();
    assert_eq!(["a", "e", "o"].map(|n| alternates(&held, n)), [1, 1, 0], "{named}");
    assert!(held.glyph("o.BRACKET.varAlt01").is_some());
    assert_eq!(write(&held).unwrap().document, named);
    // A changed range changes the layers' rules, and no other.
    let rules = held.axes.at([AxisRule { min: Some(650.0), max: None }]);
    for name in ["a", "e"] {
        for l in &mut held.glyph_mut(name).unwrap().layers {
            if !l.info.attrs.axis_rules.is_empty() {
                l.info.attrs.axis_rules = rules.clone();
            }
        }
    }
    let edited = write(&held).unwrap().document;
    assert!(edited.contains(mine) && edited.contains("name=\"currency\""), "{edited}");
    assert!(edited.contains("BRACKET.Weight_650_900") && !edited.contains("BRACKET.Weight_600_900"), "{edited}");
}

/// Alternate layers beside a rule of the document's that touches the same letter: the variable
/// font and the static ones have what they have with the same document read plainly, wherever the
/// rule stands, and a font not saved yet has what it will have once it is.
#[test]
fn exports_keep_the_order_of_the_document_s_rules() {
    use glyphcraft_interp::{InterpOptions, instance::instance_font};
    use glyphcraft_io_ufo::designspace::{read, write};
    use glyphcraft_model::Instance;

    // Whether the letter keeps its alternate layers with the rule after theirs, and before.
    let narrow = [("Weight", 600, 900), ("Width", 100, 120)];
    let cases: [(&str, Vec<&[(&str, i32, i32)]>, &[(&str, &str)], [bool; 2]); 8] = [
        ("inside", vec![&[("Weight", 700, 900)]], &[("a", "a.1")], [true, false]),
        ("the same range", vec![&narrow], &[("a", "a.1")], [true, false]),
        ("touching", vec![&[("Weight", 400, 600)]], &[("a", "a.1")], [true, false]),
        ("apart", vec![&[("Weight", 400, 500)]], &[("a", "a.1")], [true, true]),
        ("apart on the second axis", vec![&[("Weight", 700, 900), ("Width", 150, 200)]], &[("a", "a.1")], [true, true]),
        ("two sets, two glyphs", vec![&[("Weight", 400, 450)], &[("Weight", 750, 900)]], &[("x", "o"), ("a", "a.1")], [true, false]),
        ("to the letter", vec![&[("Weight", 700, 900)]], &[("x", "a")], [true, false]),
        ("to the bracket glyph", vec![&[("Weight", 700, 900)]], &[("x", "a.BRACKET.varAlt01")], [false, false]),
    ];
    let element = |sets: &[&[(&str, i32, i32)]], subs: &[(&str, &str)]| {
        let sets = sets.iter().map(|set| {
            let set = set.iter().map(|(a, lo, hi)| format!("<condition minimum=\"{lo}\" maximum=\"{hi}\" name=\"{a}\"/>"));
            format!("<conditionset>{}</conditionset>", set.collect::<String>())
        });
        let subs = subs.iter().map(|(a, b)| format!("<sub with=\"{b}\" name=\"{a}\"/>"));
        format!("<rule name=\"own\">{}{}</rule>", sets.collect::<String>(), subs.collect::<String>())
    };
    let mut f = design(vec![axis("Weight", "wght", None), axis("Width", "wdth", None)], &[&[400.0, 100.0], &[900.0, 100.0], &[400.0, 200.0]]);
    let masters: Vec<String> = f.masters.iter().map(|m| m.id.clone()).collect();
    let drawn = |w: f64| masters.iter().zip([0.0, 100.0, 40.0]).map(|(m, more)| layer(m, w + more, vec![rect(100.0)])).collect::<Vec<_>>();
    f.glyphs = GlyphTable::from_glyphs(
        [("a", 0x61, 300.0), ("o", 0x6F, 320.0), ("x", 0x78, 340.0), ("a.1", 0xE000, 360.0)]
            .map(|(n, u, w)| Arc::new(glyph(n, u, drawn(w))))
            .to_vec(),
    );
    let source = write(&f).unwrap();
    let alternates = |f: &Font| f.glyph("a").unwrap().layers.iter().filter(|l| !l.info.attrs.axis_rules.is_empty()).count();
    let places: Vec<[f64; 2]> = [410.0, 480.0, 600.0, 650.0, 790.0, 850.0].into_iter().flat_map(|w| [100.0, 120.0, 180.0].map(|x| [w, x])).collect();
    let exported = |f: &Font| {
        let v = made("rules", f);
        let font = FontRef::new(&v.compiled.bytes).unwrap();
        let mut f = f.clone();
        let from = f.instances.len();
        Arc::make_mut(&mut f.instances).extend(places.iter().map(|p| Instance {
            name: "I".into(),
            location: f.axes.at(p.iter().copied()),
            ..Instance::default()
        }));
        let mut out = Vec::new();
        for (i, p) in places.iter().enumerate() {
            let at = font.axes().location([("wght", p[0] as f32), ("wdth", p[1] as f32)]);
            let mut s = subs(&v, at.coords());
            s.sort();
            let fixed = instance_font(&f, from + i, &InterpOptions::default()).unwrap();
            let widths = ["a", "o", "x", "a.1"].map(|n| fixed.glyph(n).unwrap().layers[0].width.round());
            out.push((*p, s, widths));
        }
        out
    };
    let plain = |doc: &str, ufos: &_| {
        let f = read(&doc.replace("name=\"BRACKET.", "name=\"mine."), ufos).unwrap();
        assert_eq!(alternates(&f), 0);
        exported(&f)
    };
    for (name, sets, subs, stay) in &cases {
        for (last, second) in [(false, false), (true, true), (false, true)] {
            let name = format!("{name}, last {last}, two alternate layers {second}");
            let own = element(sets, subs);
            let open = if last { "<rules processing=\"last\">" } else { "<rules>" };
            let mut font = read(&source.document.replace("<sources>", &format!("{open}{own}</rules><sources>")), &source.ufos).unwrap();
            let bounds = if second { vec![(600.0, 700.0), (780.0, 800.0)] } else { vec![(600.0, 700.0)] };
            for (min, width) in bounds {
                let mut l = layer(&format!("alternate {min}"), width, vec![rect(50.0)]);
                l.master.clone_from(&masters[0]);
                l.info.name = Some(format!("a {min}"));
                l.info.attrs.axis_rules = font.axes.at([AxisRule { min: Some(min), max: None }, AxisRule { min: None, max: Some(120.0) }]);
                font.glyph_mut("a").unwrap().layers.push(l);
            }
            let count = alternates(&font);
            let out = write(&font).unwrap();
            assert!(out.document.contains(&own), "{name}: {}", out.document);
            if stay[0] {
                assert_eq!(exported(&font), plain(&out.document, &out.ufos), "{name}, not saved: {}", out.document);
            }
            let first = out.document.replace(&own, "").replacen("<rule name", &format!("{own}<rule name"), 1);
            for (place, doc) in [out.document.clone(), first].into_iter().enumerate() {
                let mut back = read(&doc, &out.ufos).unwrap();
                assert_eq!(alternates(&back), if stay[place] { count } else { 0 }, "{name}: {doc}");
                assert_eq!(exported(&back), plain(&doc, &out.ufos), "{name}: {doc}");
                assert_eq!(write(&back).unwrap().document, doc, "{name}");
                // A range that now reaches the other rule.
                if stay[place] {
                    for l in back.glyph_mut("a").unwrap().layers.iter_mut().filter(|l| l.info.name.as_deref() == Some("a 600")) {
                        l.info.attrs.axis_rules = font.axes.at([AxisRule { min: Some(450.0), max: None }, AxisRule { min: None, max: Some(120.0) }]);
                    }
                    let moved = write(&back).unwrap();
                    assert!(moved.document.contains(&own), "{name}: {}", moved.document);
                    assert_eq!(exported(&back), plain(&moved.document, &moved.ufos), "{name}, moved: {}", moved.document);
                    let reopened = read(&moved.document, &moved.ufos).unwrap();
                    assert_eq!((alternates(&reopened), write(&reopened).unwrap().document), (count, moved.document), "{name}");
                }
            }
        }
    }
}
