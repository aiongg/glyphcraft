//! Cases of ufo2ft's `tests/{outlineCompiler,preProcessor,fontInfoData}_test.py` at commit 541fd0e
//! (MIT License, see `NOTICE`), on fonts built in code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::plist::{Array, Dict, Number, Value};
use glyphcraft_model::{Family, SourceFormat};
use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::ps::cs::CommandSink;
use skrifa::raw::types::{Fixed, Tag};

use super::*;
use crate::components_opt::ComponentOptions;

fn ufo() -> Font {
    let mut f = sample();
    f.source.format = SourceFormat::Ufo;
    f
}

fn numbers(values: &[f64]) -> Value {
    Value::Array(Array { items: values.iter().map(|v| Value::Number(Number::float(*v).unwrap())).collect(), ..Default::default() })
}

fn part(matrix: [f64; 6]) -> Shape {
    Shape::Component(Component { transform: Transform::Matrix(matrix), ..Component::new("A", 0.0, 0.0) })
}

#[test]
fn a_scale_of_exactly_two_stays_a_component_and_a_larger_one_does_not() {
    let mut f = ufo();
    for (name, scale) in [("C", 2.0), ("D", -2.0), ("E", 2.0001), ("F", -2.0001)] {
        f.glyph_mut(name).unwrap().layers[0].shapes = vec![part([scale, 0.0, 0.0, 1.0, 0.0, 0.0])];
    }
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let scale = |name: &str| match raw(&font, gid_of(&out, name)) {
        Some(RawGlyph::Composite(c)) => Some(c.components().next().unwrap().transform.xx.to_bits()),
        _ => None,
    };
    // 2 is one step past the largest value the format holds.
    assert_eq!([scale("C"), scale("D"), scale("E"), scale("F")], [Some(0x7FFF), Some(i16::MIN), None, None]);
}

#[test]
fn a_flipped_component_is_drawn_in_from_its_first_on_curve_point_and_turned_round() {
    let n = |x: f64, y: f64, kind| Node::new(x, y, kind);
    let (on, off) = (NodeKind::Curve, NodeKind::OffCurve);
    let mut f = ufo();
    // The base glyph's node list starts with a handle.
    f.glyph_mut("A").unwrap().layers[0].shapes = vec![path(
        true,
        vec![
            n(50.0, 0.0, off),
            n(100.0, 0.0, on),
            n(150.0, 0.0, off),
            n(200.0, 50.0, off),
            n(200.0, 100.0, on),
            n(200.0, 150.0, off),
            n(150.0, 200.0, off),
            n(100.0, 200.0, on),
            n(50.0, 200.0, off),
            n(0.0, 150.0, off),
            n(0.0, 100.0, on),
            n(0.0, 50.0, off),
        ],
    )];
    f.glyph_mut("C").unwrap().layers[0].shapes = vec![part([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0])];
    let components = ComponentOptions { decompose_transformed: Some(true), ..Default::default() };
    let options = Options { remove_overlap: false, drop_implied_on_curves: false, components, ..Default::default() };
    let out = compile_ttf(&f, &options).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let Some(RawGlyph::Simple(c)) = raw(&font, gid_of(&out, "C")) else { panic!("contours") };
    assert_eq!(c.number_of_contours(), 1);
    let points: Vec<(i16, i16, bool)> = c.points().map(|p| (p.x, p.y, p.on_curve)).collect();
    assert_eq!(points[0], (-100, 0, true));
    let on_curve: Vec<(i16, i16)> = points.iter().filter(|p| p.2).map(|p| (p.0, p.1)).collect();
    assert_eq!(on_curve, [(-100, 0), (-200, 100), (-100, 200), (0, 100)]);
}

#[test]
fn a_short_vendor_id_is_padded_with_spaces() {
    let mut f = ufo();
    for (id, written) in [("A", b"A   "), ("AB", b"AB  "), ("ABC", b"ABC "), ("ABCD", b"ABCD")] {
        Arc::make_mut(&mut f.info).properties.set("vendorID", id, false);
        let out = compile_sample(&f);
        assert_eq!(FontRef::new(&out.bytes).unwrap().os2().unwrap().ach_vend_id(), Tag::new(written));
    }
}

/// The underline positions of `post` and of the `CFF ` Top DICT. `lib` is the lib's
/// `public.openTypePostUnderlinePosition`, `info` the `fontinfo.plist` position and `thickness`
/// the `fontinfo.plist` thickness.
fn underlines(lib: Option<f64>, info: Option<f64>, thickness: f64) -> (i16, i32) {
    let real = |v: f64| Value::Number(Number::float(v).unwrap());
    let mut f = ufo();
    let master = &mut Arc::make_mut(&mut f.masters)[0];
    if let Some(v) = lib {
        master.user_data.0.insert(crate::drawing::POST_UNDERLINE_POSITION, real(v));
    }
    let mut file = Dict::new();
    if let Some(v) = info {
        file.insert("postscriptUnderlinePosition", real(v));
    }
    master.extra.insert(Family::Ufo, "fontinfo.plist", Value::Dict(file));
    // The reader stores ufo2ft's default for a position the file does not state.
    master.params.set("underlinePosition", real(info.unwrap_or(-75.0)));
    master.params.set("underlineThickness", real(thickness));
    let out = compile_otf(&f);
    let post = FontRef::new(&out.bytes).unwrap().post().unwrap().underline_position().to_i16();
    let cff = dicts(&out.bytes).top.iter().find_map(|e| if let Entry::UnderlinePosition(v) = e { Some(v.to_i32()) } else { None });
    // The Top DICT leaves its default out.
    (post, cff.unwrap_or(-100))
}

#[test]
fn the_post_underline_position_of_the_lib_is_kept_apart_from_the_postscript_one() {
    assert_eq!(underlines(None, Some(-200.0), 50.0), (-200, -200));
    assert_eq!(underlines(None, None, 50.0), (-75, -75));
    assert_eq!(underlines(Some(-485.0), Some(-42.0), 50.0), (-485, -42));
    // Without a PostScript position, the line's centre is half its thickness below its top.
    assert_eq!(underlines(Some(-485.0), None, 100.0), (-485, -535));
    assert_eq!(underlines(Some(-485.0), None, 43.0), (-485, -506), "−506.5 rounds up");
}

/// The Private DICT of a UFO with these blue zones, and other values than the defaults for the rest.
fn private(blues: &[f64], other: &[f64], family: &[f64], family_other: &[f64]) -> Vec<Entry> {
    let mut f = ufo();
    let lists = [
        ("postscriptBlueValues", blues),
        ("postscriptOtherBlues", other),
        ("postscriptFamilyBlues", family),
        ("postscriptFamilyOtherBlues", family_other),
    ];
    for (name, values) in lists {
        param(&mut f, name, numbers(values));
    }
    int_param(&mut f, "postscriptBlueFuzz", 2);
    int_param(&mut f, "postscriptBlueShift", 8);
    param(&mut f, "postscriptBlueScale", real(0.049_736));
    param(&mut f, "postscriptForceBold", Value::Bool(true));
    dicts(&compile_otf(&f).bytes).private
}

/// The two edges of each alignment zone.
type Zones = Vec<(Fixed, Fixed)>;

#[test]
fn blue_values_are_written_with_their_companions_only_when_there_is_a_zone() {
    let zones = |list: &[(i32, i32)]| list.iter().map(|&(a, b)| (Fixed::from_i32(a), Fixed::from_i32(b))).collect::<Vec<_>>();
    let found = |p: &[Entry]| -> [Option<Zones>; 4] {
        let pick = |f: fn(&Entry) -> Option<Zones>| p.iter().find_map(f);
        [
            pick(|e| if let Entry::BlueValues(b) = e { Some(b.values().to_vec()) } else { None }),
            pick(|e| if let Entry::OtherBlues(b) = e { Some(b.values().to_vec()) } else { None }),
            pick(|e| if let Entry::FamilyBlues(b) = e { Some(b.values().to_vec()) } else { None }),
            pick(|e| if let Entry::FamilyOtherBlues(b) = e { Some(b.values().to_vec()) } else { None }),
        ]
    };
    let companions =
        |p: &[Entry]| p.contains(&Entry::BlueFuzz(fixed(2.0))) && p.contains(&Entry::BlueShift(fixed(8.0))) && p.contains(&Entry::ForceBold(true));
    let (main, low) = ([-12.0, 0.0, 486.0, 498.0, 712.0, 724.0], [-217.0, -205.0]);
    let (main_zones, low_zones) = (zones(&[(-12, 0), (486, 498), (712, 724)]), zones(&[(-217, -205)]));

    let all = private(&main, &low, &main, &low);
    assert_eq!(found(&all), [Some(main_zones.clone()), Some(low_zones.clone()), Some(main_zones), Some(low_zones.clone())]);
    assert!(companions(&all), "{all:?}");

    let none = private(&[], &[], &[], &[]);
    assert_eq!(found(&none), [None, None, None, None]);
    let companion = |e: &Entry| matches!(e, Entry::BlueFuzz(_) | Entry::BlueShift(_) | Entry::BlueScale(_) | Entry::ForceBold(_));
    assert!(!none.iter().any(companion), "{none:?}");

    let some = private(&[], &low, &[], &[]);
    assert_eq!(found(&some), [None, Some(low_zones), None, None]);
    assert!(companions(&some), "{some:?}");
}

/// The reader keeps blue values and stem lists it cannot turn into zones and stems as the file has
/// them. Zones and stems set since are what the font exports; a parameter the user made stays.
#[test]
fn zones_and_stems_set_since_replace_the_lists_kept_from_a_ufo() {
    let keys = ["BlueValues", "OtherBlues", "StemSnapH", "StemSnapV"];
    // The four lists of a font with these zones and stem widths (horizontal, vertical).
    let lists = |kept: bool, zones: &[(f64, f64)], overshoot: f64, stems: [f64; 2]| -> Vec<Vec<f64>> {
        let mut f = ufo();
        f.stems = vec![
            glyphcraft_model::StemDef { horizontal: true, ..Default::default() },
            glyphcraft_model::StemDef { horizontal: false, ..Default::default() },
        ]
        .into();
        let m = &mut Arc::make_mut(&mut f.masters)[0];
        for v in m.metric_values.values_mut() {
            v.over = 0.0;
        }
        m.metric_values.on_mut(f.metrics[0].id).unwrap().over = overshoot;
        m.zones = zones.iter().map(|&(pos, size)| glyphcraft_model::AlignmentZone { pos, size }).collect();
        m.stem_values = glyphcraft_model::Keyed::as_read(stems.to_vec());
        for (name, values) in [
            ("postscriptBlueValues", [-11.0, 0.0]),
            ("postscriptOtherBlues", [-222.0, -205.0]),
            ("postscriptStemSnapH", [33.0, 44.0]),
            ("postscriptStemSnapV", [77.0, 88.0]),
        ] {
            let mut p = glyphcraft_model::Param::new(name, numbers(&values));
            if kept {
                p.extra.push(Family::Ufo, glyphcraft_model::AS_WRITTEN, Value::Number(Number::int(1)));
            }
            m.params.0.push(p);
        }
        let top = m.metric_values.on(f.metrics[0].id).unwrap().pos;
        let written = crate::cff::private_dict_entries(&f, &f.default_target().unwrap(), &mut Vec::new()).unwrap();
        // The overshoot's zone is told by its size, whatever the metric's position.
        let shown = |v: f64| if overshoot != 0.0 && v >= top { v - top } else { v };
        keys.iter().map(|k| written.iter().find(|(n, _)| n == k).unwrap().1.iter().map(|v| shown(*v)).collect()).collect()
    };
    let (blues, other, h, v) = (vec![-11.0, 0.0], vec![-222.0, -205.0], vec![33.0, 44.0], vec![77.0, 88.0]);
    let file = vec![blues, other.clone(), h.clone(), v.clone()];
    assert_eq!(lists(true, &[], 0.0, [0.0, 0.0]), file, "nothing set: the file's lists");
    // One list of zones makes both kinds of blue values.
    assert_eq!(lists(true, &[(500.0, 13.0)], 0.0, [0.0, 0.0]), [vec![500.0, 513.0], vec![], h.clone(), v.clone()]);
    assert_eq!(lists(true, &[(-300.0, -9.0)], 0.0, [0.0, 0.0]), [vec![], vec![-309.0, -300.0], h.clone(), v.clone()]);
    assert_eq!(lists(true, &[], 14.0, [0.0, 0.0]), [vec![0.0, 14.0], vec![], h.clone(), v.clone()], "a metric's overshoot is a zone");
    // Each direction of stems by itself.
    assert_eq!(lists(true, &[], 0.0, [52.0, 0.0]), [file[0].clone(), other.clone(), vec![52.0], v]);
    assert_eq!(lists(true, &[], 0.0, [0.0, 91.0]), [file[0].clone(), other, h, vec![91.0]]);
    assert_eq!(lists(false, &[(500.0, 13.0)], 14.0, [52.0, 91.0]), file, "the user's own parameters");
}

/// A UFO's family blues are ordinary parameters and win over Family Alignment Zones; the export says
/// so when that changes what is written.
#[test]
fn family_alignment_zones_that_a_ufos_family_blues_replace_are_named() {
    let (top, bottom) = ([700.0, 712.0], [-212.0, -200.0]);
    let run = |lists: &[(&str, &[f64])], zones: &str| {
        let mut f = ufo();
        let mut params: Vec<_> = lists.iter().map(|(name, v)| glyphcraft_model::Param::new(*name, numbers(v))).collect();
        if !zones.is_empty() {
            params.push(glyphcraft_model::Param::new("Family Alignment Zones", glyphcraft_model::plist::openstep::parse_value(zones).unwrap()));
        }
        Arc::make_mut(&mut f.info).params.0.extend(params);
        let mut warnings = Vec::new();
        let written = crate::cff::private_dict_entries(&f, &f.default_target().unwrap(), &mut warnings).unwrap();
        let list = |k: &str| written.iter().find(|(n, _)| *n == k).unwrap().1.clone();
        let said: Vec<String> = warnings.into_iter().filter(|w| w.contains("Family Alignment Zones")).collect();
        (list("FamilyBlues"), list("FamilyOtherBlues"), said)
    };
    let zones = "({pos = 700; size = 15;}, {pos = -200; size = -15;})";
    let both: [(&str, &[f64]); 2] = [("postscriptFamilyBlues", &top), ("postscriptFamilyOtherBlues", &bottom)];
    let (blues, other, said) = run(&both, zones);
    assert_eq!((blues, other, said.len()), (top.to_vec(), bottom.to_vec(), 1), "{said:?}");
    assert!(said[0].contains("`postscriptFamilyBlues` and `postscriptFamilyOtherBlues`"), "{said:?}");
    // Each list by itself: the zones are written where the font has no list.
    let (blues, other, said) = run(&both[..1], zones);
    assert_eq!((blues, other, said.len()), (top.to_vec(), vec![-215.0, -200.0], 1), "{said:?}");
    assert!(!said[0].contains("postscriptFamilyOtherBlues"), "{said:?}");
    // Nothing is lost: no zones, no lists, or zones that say what the lists say.
    for (lists, zones) in [(&both[..], ""), (&[][..], zones), (&both[..], "({pos = 700; size = 12;}, {pos = -200; size = -12;})")] {
        assert_eq!(run(lists, zones).2, Vec::<String>::new(), "{zones}");
    }
}

/// Where glyph `gid`'s charstring moves and draws to. [`drawn`] gives whole units, as `FreeType`
/// does.
fn stated_points(out: &Compiled, gid: GlyphId) -> Vec<(f64, f64)> {
    #[derive(Default)]
    struct Pen(Vec<(f64, f64)>);
    impl CommandSink for Pen {
        fn move_to(&mut self, x: Fixed, y: Fixed) {
            self.0.push((x.to_f64(), y.to_f64()));
        }
        fn line_to(&mut self, x: Fixed, y: Fixed) {
            self.0.push((x.to_f64(), y.to_f64()));
        }
        fn curve_to(&mut self, _: Fixed, _: Fixed, _: Fixed, _: Fixed, x: Fixed, y: Fixed) {
            self.0.push((x.to_f64(), y.to_f64()));
        }
        fn close(&mut self) {}
    }
    let font = FontRef::new(&out.bytes).unwrap();
    let table = font.table_data(Tag::new(b"CFF ")).unwrap();
    let cff = CffFontRef::new_cff(table.as_bytes(), 0, None).unwrap();
    let mut pen = Pen::default();
    cff.evaluate_charstring(&cff.subfont(0, &[]).unwrap(), gid, &[], &mut pen).unwrap();
    pen.0
}

#[test]
fn cff_coordinates_are_rounded_within_the_tolerance() {
    let n = |x: f64, y: f64, kind| Node::new(x, y, kind);
    let (on, off) = (NodeKind::Curve, NodeKind::OffCurve);
    let mut f = ufo();
    f.glyph_mut("D").unwrap().layers[0].shapes = vec![path(
        true,
        vec![
            n(150.66, 197.32, on),
            n(117.0, 197.32, off),
            n(90.33, 170.33, off),
            n(90.33, 137.0, on),
            n(90.33, 103.67, off),
            n(117.0, 77.01, off),
            n(150.66, 77.01, on),
            n(183.99, 77.01, off),
            n(210.65, 103.67, off),
            n(210.65, 137.0, on),
            n(210.65, 170.33, off),
            n(183.99, 197.32, off),
        ],
    )];
    let whole = [(151.0, 197.0), (90.0, 137.0), (151.0, 77.0), (211.0, 137.0), (151.0, 197.0)];
    let near = [(150.66, 197.0), (90.0, 137.0), (150.66, 77.0), (210.65, 137.0), (150.66, 197.0)];
    let kept = [(150.66, 197.32), (90.33, 137.0), (150.66, 77.01), (210.65, 137.0), (150.66, 197.32)];
    for (tolerance, expected) in [(None, whole), (Some(0.5), whole), (Some(0.34), near), (Some(0.0), kept)] {
        let cff = CffOptions { round_tolerance: tolerance, ..Default::default() };
        let options = Options { remove_overlap: false, cff, ..Default::default() };
        let out = compile(&f, &f.default_target().unwrap(), Flavour::Cff, &options).unwrap();
        let points = stated_points(&out, gid_of(&out, "D"));
        assert_eq!(points.len(), expected.len(), "{tolerance:?}: {points:?}");
        for ((x, y), (a, b)) in points.iter().zip(expected) {
            assert!((x - a).abs() < 0.005 && (y - b).abs() < 0.005, "{tolerance:?}: {points:?}");
        }
    }
}

#[test]
fn repeated_production_names_are_numbered_past_the_names_in_use() {
    let mut f = ufo();
    for name in ["ab", "ab.1", "a-b", "a+b", "ba"] {
        f.add_glyph(name, Vec::new(), 500.0).unwrap();
    }
    f.glyph_mut("ba").unwrap().info.production = Some("ab".into());
    let names = post_names(&compile_sample(&f));
    assert_eq!(["ab", "ab.1", "a-b", "a+b", "ba"].map(|n| names[n].as_str()), ["ab", "ab.1", "ab.2", "ab.3", "ab.4"]);
}

#[test]
fn a_production_name_of_more_than_63_characters_is_written_with_a_warning() {
    let long = "a".repeat(64);
    let mut f = ufo();
    f.add_glyph(&long, Vec::new(), 500.0).unwrap();
    f.glyph_mut("A").unwrap().info.production = Some("uni0041".into());
    let out = compile_sample(&f);
    assert_eq!(post_names(&out)[&long], long);
    assert!(out.warnings.iter().any(|w| w.contains("longer than 63 characters") && w.contains(&long)), "{:?}", out.warnings);
}

/// ufo2ft at this commit writes such a name with encoding 1; fontc 1.0.0 and ufo2ft 3.9.1 write 10
/// (`compile.namePlatforms`).
#[test]
fn a_name_outside_the_basic_plane_is_written_in_full() {
    let mut f = ufo();
    Arc::make_mut(&mut f.info).properties.set("designers", "Designer \u{1F600}", true);
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(names(&font, StringId::DESIGNER), ["Designer \u{1F600}"]);
    let table = font.name().unwrap();
    let encodings: Vec<u16> = table.name_record().iter().filter(|r| r.name_id() == StringId::DESIGNER).map(|r| r.encoding_id()).collect();
    assert_eq!(encodings, [10]);
}

/// A list kept from a UFO that the user gave a value is the one exported, whatever zones and stems the
/// master has; the other list of blue values is still the zones'.
#[test]
fn a_kept_list_the_user_set_comes_before_the_masters_zones_and_stems() {
    let names = ["postscriptBlueValues", "postscriptOtherBlues", "postscriptStemSnapH", "postscriptStemSnapV"];
    let keys = ["BlueValues", "OtherBlues", "StemSnapH", "StemSnapV"];
    let of_file = [[-11.0, 0.0], [-222.0, -205.0], [33.0, 44.0], [77.0, 88.0]];
    let of_user = [[480.0, 495.0], [-260.0, -245.0], [35.0, 46.0], [79.0, 92.0]];
    let of_master = [vec![500.0, 513.0], vec![-309.0, -300.0], vec![52.0], vec![91.0]];
    for set in 0..names.len() {
        let mut f = ufo();
        f.stems = [true, false].map(|horizontal| glyphcraft_model::StemDef { horizontal, ..Default::default() }).to_vec().into();
        let m = &mut Arc::make_mut(&mut f.masters)[0];
        m.metric_values.values_mut().for_each(|v| v.over = 0.0);
        m.zones = [(500.0, 13.0), (-300.0, -9.0)].map(|(pos, size)| glyphcraft_model::AlignmentZone { pos, size }).to_vec();
        m.stem_values = glyphcraft_model::Keyed::as_read(vec![52.0, 91.0]);
        for (i, name) in names.iter().enumerate() {
            let mut p = glyphcraft_model::Param::new(*name, numbers(&of_file[i]));
            p.extra.push(Family::Ufo, glyphcraft_model::AS_WRITTEN, Value::Number(Number::int(1)));
            if i == set {
                p.set_value(numbers(&of_user[i]));
            }
            m.params.0.push(p);
        }
        let written = crate::cff::private_dict_entries(&f, &f.default_target().unwrap(), &mut Vec::new()).unwrap();
        for (i, key) in keys.iter().enumerate() {
            let want = if i == set { of_user[i].to_vec() } else { of_master[i].clone() };
            assert_eq!(written.iter().find(|(n, _)| n == key).unwrap().1, want, "{key} with {} set", names[set]);
        }
    }
}

/// A list no font can hold is not exported, nor is part of it: the zones and stems are, with a warning.
#[test]
fn a_list_that_is_no_list_of_pairs_or_numbers_gives_way_to_the_zones_and_stems() {
    let text = |t: &str| Value::Array(Array { items: vec![Value::String(t.into())], ..Default::default() });
    let long: Vec<f64> = (0..15).map(|i| f64::from(i) * 20.0).collect();
    let cases = [
        ("postscriptBlueValues", "BlueValues", numbers(&[-20.0, 0.0, 480.0]), vec![500.0, 513.0], true),
        ("postscriptOtherBlues", "OtherBlues", numbers(&[-250.0]), vec![-309.0, -300.0], true),
        ("postscriptBlueValues", "BlueValues", text("low"), vec![500.0, 513.0], true),
        ("postscriptStemSnapH", "StemSnapH", text("wide"), vec![52.0], true),
        ("postscriptStemSnapH", "StemSnapH", numbers(&[35.0, 46.0, 58.0]), vec![35.0, 46.0, 58.0], false),
        // Cut after the seventh pair, as the UFO writer cuts it.
        ("postscriptBlueValues", "BlueValues", numbers(&long), long[..14].to_vec(), false),
        ("postscriptBlueValues", "BlueValues", numbers(&[]), Vec::new(), false),
    ];
    for (name, key, value, want, warns) in cases {
        let mut f = ufo();
        f.stems = [true, false].map(|horizontal| glyphcraft_model::StemDef { horizontal, ..Default::default() }).to_vec().into();
        let m = &mut Arc::make_mut(&mut f.masters)[0];
        m.metric_values.values_mut().for_each(|v| v.over = 0.0);
        m.zones = [(500.0, 13.0), (-300.0, -9.0)].map(|(pos, size)| glyphcraft_model::AlignmentZone { pos, size }).to_vec();
        m.stem_values = glyphcraft_model::Keyed::as_read(vec![52.0, 91.0]);
        m.params.0.push(glyphcraft_model::Param::new(name, value.clone()));
        let mut warnings = Vec::new();
        let written = crate::cff::private_dict_entries(&f, &f.default_target().unwrap(), &mut warnings).unwrap();
        assert_eq!(written.iter().find(|(n, _)| *n == key).unwrap().1, want, "{name} {value:?}");
        assert_eq!(warnings.iter().filter(|w| w.contains(&format!("`{name}` was not used"))).count(), usize::from(warns), "{warnings:?}");
    }
}
