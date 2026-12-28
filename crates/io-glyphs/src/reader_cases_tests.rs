//! Reading cases of the reference compilers' own tests: what a value in a `.glyphs` source means.
//!
//! Expected values are those of fontc's unit tests (<https://github.com/googlefonts/fontc> at
//! 4504578, Apache-2.0: `glyphs-reader/src/font.rs`, `glyphs2fontir/src/source.rs`) and glyphsLib's
//! (<https://github.com/googlefonts/glyphsLib> at a8ceb23, Apache-2.0:
//! `tests/builder/axes_test.py`, `tests/parser_test.py`); the sources here are our own. Every case
//! has a name, and one run reports each case that differs.
use glyphcraft_model::axes::{self, instance_axis_value};
use glyphcraft_model::{AxisRule, PerAxis, StyleClass};

use super::*;

/// The differences found, one line for each case.
#[derive(Default)]
struct Report(Vec<String>);

impl Report {
    fn check<T: PartialEq + std::fmt::Debug>(&mut self, case: &str, got: T, want: T) {
        if got != want {
            self.0.push(format!("{case}: {got:?}, expected {want:?}"));
        }
    }

    fn finish(self) {
        assert!(self.0.is_empty(), "{} cases differ:\n{}", self.0.len(), self.0.join("\n"));
    }
}

/// A master or an instance of a one-axis family: its name, design value, `Axis Location` and
/// (instances) weight or width class.
#[derive(Clone, Copy)]
struct At<'a>(&'a str, f64, Option<&'a str>, Option<f64>);

/// An `Axis Location` parameter list with `location`, or an empty string.
fn located(axis: &str, location: Option<&str>) -> String {
    let entry = |l: &str| format!("customParameters = ({{name = \"Axis Location\"; value = ({{Axis = {axis}; Location = {l};}});}});\n");
    location.map(entry).unwrap_or_default()
}

/// A format 3 source with one axis and no glyphs. `params`: the font's parameters.
fn family(tag: &str, params: &str, masters: &[At<'_>], instances: &[At<'_>]) -> Font {
    let axis = match tag {
        "wght" => "Weight",
        "wdth" => "Width",
        _ => "Other",
    };
    let class = if tag == "wdth" { "widthClass" } else { "weightClass" };
    let masters: Vec<String> = masters
        .iter()
        .enumerate()
        .map(|(i, At(name, design, location, _))| {
            format!("{{\naxesValues = ({design});\n{}id = m{i};\nname = \"{name}\";\n}}", located(axis, *location))
        })
        .collect();
    let instances: Vec<String> = instances
        .iter()
        .map(|At(name, design, location, value)| {
            let class = value.map(|v| format!("{class} = {v};\n")).unwrap_or_default();
            format!("{{\naxesValues = ({design});\n{}name = \"{name}\";\n{class}}}", located(axis, *location))
        })
        .collect();
    let text = format!(
        "{{\n.formatVersion = 3;\naxes = ({{name = {axis}; tag = {tag};}});\ncustomParameters = ({params});\nfamilyName = Cases;\nfontMaster = ({});\n\
         glyphs = ();\ninstances = ({});\nunitsPerEm = 1000;\n}}\n",
        masters.join(",\n"),
        instances.join(",\n")
    );
    read(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

/// `v` as `fvar` stores it.
fn fixed(v: f64) -> f64 {
    (v * 65_536.0).round() / 65_536.0
}

struct AxisCase<'a> {
    name: &'a str,
    tag: &'a str,
    params: &'a str,
    masters: &'a [At<'a>],
    instances: &'a [At<'a>],
    /// The map's points, by user value.
    points: Vec<(f64, f64)>,
    default: f64,
}

#[test]
fn axis_maps() {
    const LIGHT_30: At<'static> = At("Light", 30.0, None, None);
    const REGULAR_80: At<'static> = At("Regular", 80.0, None, None);
    const BOLD_200: At<'static> = At("Bold", 200.0, None, None);
    let between = fixed(400.0 + 100.0 / 3.0);
    let case = |name, tag, params, masters, instances, points: &[(f64, f64)], default| AxisCase {
        name,
        tag,
        params,
        masters,
        instances,
        points: points.to_vec(),
        default,
    };
    let cases = [
        case(
            "instances that span the masters",
            "wght",
            "",
            &[REGULAR_80, BOLD_200],
            &[At("Regular", 80.0, None, None), At("Bold", 200.0, None, Some(700.0))],
            &[(400.0, 80.0), (700.0, 200.0)],
            400.0,
        ),
        case(
            "instances drawn out to a lighter master",
            "wght",
            "",
            &[LIGHT_30, REGULAR_80, BOLD_200],
            &[At("Regular", 80.0, None, None), At("Bold", 200.0, None, Some(700.0))],
            &[(275.0, 30.0), (400.0, 80.0), (700.0, 200.0)],
            400.0,
        ),
        case(
            "a falling map drawn out",
            "wght",
            "",
            &[LIGHT_30, REGULAR_80, BOLD_200],
            &[At("Regular", 80.0, None, None), At("Light", 200.0, None, Some(300.0))],
            &[(300.0, 200.0), (400.0, 80.0), (441.666_671_752_929_7, 30.0)],
            400.0,
        ),
        case(
            "a map that cannot be drawn out",
            "wght",
            "",
            &[REGULAR_80, BOLD_200],
            &[At("Regular", 80.0, None, None), At("Black", 100.0, None, Some(900.0))],
            &[(80.0, 80.0), (200.0, 200.0)],
            80.0,
        ),
        case(
            "instances beyond the masters",
            "wght",
            "",
            &[REGULAR_80, BOLD_200],
            &[
                At("Light", 30.0, None, Some(300.0)),
                At("Regular", 80.0, None, None),
                At("SemiBold", 150.0, None, Some(600.0)),
                At("Black", 250.0, None, Some(900.0)),
            ],
            &[(400.0, 80.0), (600.0, 150.0), (750.0, 200.0)],
            400.0,
        ),
        case(
            "a default master between two instances",
            "wght",
            "",
            &[LIGHT_30, REGULAR_80, BOLD_200],
            &[
                At("Light", 30.0, None, Some(300.0)),
                At("Book", 70.0, None, Some(400.0)),
                At("Medium", 100.0, None, Some(500.0)),
                At("Bold", 200.0, None, Some(700.0)),
            ],
            &[(300.0, 30.0), (400.0, 70.0), (between, 80.0), (500.0, 100.0), (700.0, 200.0)],
            between,
        ),
        case(
            "one master the only instance is not at",
            "wght",
            "",
            &[At("Regular", 400.0, None, None)],
            &[At("Regular", 100.0, None, None)],
            &[(400.0, 400.0)],
            400.0,
        ),
        case(
            "one master and an instance at the normal width",
            "wdth",
            "",
            &[At("Regular", 5.0, None, None)],
            &[At("Regular", 100.0, None, None)],
            &[(5.0, 5.0)],
            5.0,
        ),
        case(
            "an unmapped instance beyond the masters",
            "wght",
            "",
            &[At("Regular", 400.0, None, None), At("Bold", 700.0, None, None)],
            &[At("Regular", 400.0, None, None), At("Black", 900.0, None, Some(900.0))],
            &[(400.0, 400.0), (700.0, 700.0)],
            400.0,
        ),
        case(
            "width classes",
            "wdth",
            "",
            &[At("Condensed", 22.0, None, None), At("Extended", 62.0, None, None)],
            &[At("Condensed", 22.0, None, Some(1.0)), At("Regular", 41.0, None, None), At("Extended", 62.0, None, Some(9.0))],
            &[(50.0, 22.0), (100.0, 41.0), (200.0, 62.0)],
            50.0,
        ),
        // fontc also puts the instance at 2020 on this identity map, which changes nothing.
        case(
            "an axis without classes",
            "YEAR",
            "",
            &[At("1979", 1979.0, None, None), At("2050", 2050.0, None, None)],
            &[At("1979", 1979.0, None, None), At("2020", 2020.0, None, None), At("2050", 2050.0, None, None)],
            &[(1979.0, 1979.0), (2050.0, 2050.0)],
            1979.0,
        ),
        case(
            "Axis Location beyond the masters",
            "wght",
            "",
            &[At("Regular", 80.0, Some("400"), None), At("Bold", 200.0, Some("700"), None)],
            &[At("Regular", 80.0, None, None), At("Bold", 200.0, None, Some(700.0)), At("Black", 250.0, Some("900"), Some(900.0))],
            &[(400.0, 80.0), (700.0, 200.0)],
            400.0,
        ),
        case(
            "Axis Location of an instance over a master's",
            "wght",
            "",
            &[At("Regular", 80.0, Some("400"), None), At("Bold", 200.0, Some("700"), None)],
            &[At("Black", 250.0, Some("700"), Some(900.0))],
            &[(400.0, 80.0), (611.764_709_472_656_2, 200.0)],
            400.0,
        ),
        case(
            "Axis Location that turns back",
            "wdth",
            "",
            &[At("Condensed", 300.0, Some("300"), None), At("Normal", 500.0, Some("500"), None)],
            &[At("Condensed", 300.0, None, Some(3.0)), At("Semi Condensed", 400.0, Some("85"), Some(4.0)), At("Normal", 500.0, None, None)],
            &[(85.0, 400.0), (300.0, 300.0), (500.0, 500.0)],
            300.0,
        ),
        case(
            "instances without an Axis Location beside masters with one",
            "opsz",
            "",
            &[At("Text", 1.0, Some("16"), None), At("Display", 2.0, Some("36"), None)],
            &[At("Text", 1.0, None, None), At("Display", 2.0, None, None)],
            &[(16.0, 1.0), (36.0, 2.0)],
            16.0,
        ),
        case(
            "Axis Location on some instances",
            "wght",
            "",
            &[At("Regular", 0.0, Some("400"), None), At("Medium", 8.0, Some("500"), None), At("Bold", 10.0, Some("700"), None)],
            &[At("SemiMedium", 4.0, None, Some(450.0)), At("SemiBold", 8.5, Some("600"), Some(600.0))],
            &[(400.0, 0.0), (500.0, 8.0), (600.0, 8.5), (700.0, 10.0)],
            400.0,
        ),
        case(
            "Axis Location on one master only",
            "wght",
            "",
            &[At("Regular", 80.0, Some("350"), None), At("Bold", 200.0, None, None)],
            &[At("Regular", 80.0, None, None), At("Bold", 200.0, None, Some(700.0))],
            &[(400.0, 80.0), (700.0, 200.0)],
            400.0,
        ),
        case(
            "Axis Location with a fraction, and as text",
            "wght",
            "",
            &[At("Regular", 0.0, Some("400.75"), None), At("Bold", 10.0, Some("\"700\""), None)],
            &[],
            &[(400.75, 0.0), (700.0, 10.0)],
            400.75,
        ),
        case(
            "Axis Mappings beyond the masters",
            "wght",
            "{name = \"Axis Mappings\"; value = {wght = {300 = 30; 400 = 80; 700 = 200; 900 = 250;};};}",
            &[REGULAR_80, BOLD_200],
            &[At("Black", 250.0, None, Some(800.0))],
            &[(300.0, 30.0), (400.0, 80.0), (700.0, 200.0), (900.0, 250.0)],
            400.0,
        ),
        case(
            "Axis Mappings that no master is on",
            "wght",
            "{name = \"Axis Mappings\"; value = {wght = {400 = 40; 700 = 70;};};}",
            &[At("Regular", 40.0, None, None), At("Medium", 50.0, None, None), At("Bold", 70.0, None, None)],
            &[],
            &[(400.0, 40.0), (700.0, 70.0)],
            400.0,
        ),
        case(
            "two user values for one design value",
            "wght",
            "{name = \"Axis Mappings\"; value = {wght = {100 = 40; 400 = 57; 450 = 57; 500 = 62; 700 = 73;};};}",
            &[At("Thin", 40.0, None, None), At("Regular", 62.0, None, None), At("Bold", 73.0, None, None)],
            &[],
            &[(100.0, 40.0), (400.0, 57.0), (450.0, 57.0), (500.0, 62.0), (700.0, 73.0)],
            500.0,
        ),
        case(
            "empty Axis Mappings",
            "wght",
            "{name = \"Axis Mappings\"; value = {};}",
            &[REGULAR_80, BOLD_200],
            &[At("Regular", 80.0, None, None), At("Bold", 200.0, None, Some(700.0))],
            &[(400.0, 80.0), (700.0, 200.0)],
            400.0,
        ),
        case(
            "two instances at one user value",
            "wght",
            "",
            &[At("Light", 40.0, None, None), At("Bold", 90.0, None, None)],
            &[At("Light", 40.0, None, Some(300.0)), At("Bold", 90.0, None, Some(700.0)), At("Light 2", 50.0, None, Some(300.0))],
            &[(200.0, 40.0), (300.0, 50.0), (700.0, 90.0)],
            200.0,
        ),
        case(
            "a virtual master with text locations",
            "wght",
            "{name = \"Virtual Master\"; value = ({Axis = Weight; Location = \"150\";});}",
            &[At("Regular", 723.0, None, None)],
            &[],
            &[(150.0, 150.0), (723.0, 723.0)],
            723.0,
        ),
        case(
            "a virtual master without a number",
            "wght",
            "{name = \"Virtual Master\"; value = ({Axis = Weight; Location = 150;}, {Axis = Contrast; Location = Light;});}",
            &[At("Regular", 723.0, None, None)],
            &[],
            &[(723.0, 723.0)],
            723.0,
        ),
    ];
    let mut report = Report::default();
    for c in cases {
        let mut font = family(c.tag, c.params, c.masters, c.instances);
        // The defaults are those of fonts built from the master the other compilers take.
        let origin = axes::reference_origin(&font).unwrap().id.clone();
        Arc::make_mut(&mut font.info).params.set(axes::ORIGIN, Value::String(Str::new(origin)));
        let map = axes::mapping(&font, 0);
        report.check(c.name, (map.pairs().to_vec(), map.default), (c.points, c.default));
    }
    report.finish();
}

/// The user values the weight classes of static instances come from (glyphsLib's
/// `test_instance_mapping_*`, `test_axis_location_beyond_masters`).
#[test]
fn instances_keep_the_class_a_map_leaves_out() {
    let masters = [At("Regular", 80.0, None, None), At("Bold", 200.0, None, None)];
    let mut located = masters;
    (located[0].2, located[1].2) = (Some("400"), Some("700"));
    // What the case is about, the masters, the instances, and the locations expected.
    type Case<'a> = (&'a str, &'a [At<'a>], &'a [At<'a>], &'a [f64]);
    let cases: [Case<'_>; 4] = [
        (
            "beyond the masters",
            &masters,
            &[
                At("Light", 30.0, None, Some(300.0)),
                At("Regular", 80.0, None, None),
                At("SemiBold", 150.0, None, Some(600.0)),
                At("Black", 250.0, None, Some(900.0)),
            ],
            &[300.0, 400.0, 600.0, 900.0],
        ),
        ("an unusable map", &masters, &[At("Regular", 80.0, None, None), At("Black", 100.0, None, Some(900.0))], &[400.0, 900.0]),
        (
            "one master",
            &[At("Regular", 400.0, None, None)],
            &[At("Regular", 100.0, None, None), At("Bold", 147.0, None, Some(700.0)), At("Thin", 20.0, None, Some(100.0))],
            &[400.0, 700.0, 100.0],
        ),
        (
            "Axis Location beyond the masters",
            &located,
            &[At("Regular", 80.0, None, None), At("Bold", 200.0, None, Some(700.0)), At("Black", 250.0, Some("900"), Some(800.0))],
            &[400.0, 700.0, 900.0],
        ),
    ];
    let mut report = Report::default();
    for (name, masters, instances, want) in cases {
        let font = family("wght", "", masters, instances);
        let got: Vec<f64> = font.instances.iter().map(|i| instance_axis_value(&font, 0, i)).collect();
        report.check(name, got, want.to_vec());
    }
    report.finish();
}

/// fontc's `find_default_master`, `unnamed_v3_master_is_default` and `vf_origin_*`; glyphsLib's
/// `test_custom_parameter_vfo_*`.
#[test]
fn the_default_master() {
    let origin = |params: &str, names: &[&str]| {
        let masters: Vec<At<'_>> = names.iter().zip([1.0, 2.0, 3.0, 4.0, 5.0]).map(|(n, at)| At(n, at, None, None)).collect();
        let font = family("wght", params, &masters, &[]);
        axes::reference_origin(&font).map(|m| m.name.clone()).unwrap_or_default()
    };
    let mut report = Report::default();
    let by_name: [(&str, &[&str], &str); 5] = [
        ("shared words without Regular", &["Expanded Thin Italic", "Expanded Italic", "Expanded Bold Italic"], "Expanded Italic"),
        ("shared words with Regular", &["Regular Foo Bar", "Regular Foo Baz", "Regular Foo"], "Regular Foo"),
        ("shared words beside Regular", &["Condensed Thin", "Condensed Light", "Condensed Regular"], "Condensed Regular"),
        ("Regular", &["Thin", "Light", "Regular", "Medium", "Bold"], "Regular"),
        ("the first", &["Foo", "Bar", "Baz"], "Foo"),
    ];
    for (case, names, want) in by_name {
        report.check(case, origin("", names), want.to_string());
    }
    let names = ["Light", "Regular", "Regular Text"];
    for (case, params, want) in [
        ("by id", "{name = \"Variable Font Origin\"; value = m2;}", "Regular Text"),
        ("by name", "{name = \"Variation Font Origin\"; value = \"Regular Text\";}", "Regular Text"),
        ("by the older name, switched off", "{disabled = 1; name = \"Variation Font Origin\"; value = \"Regular Text\";}", "Regular"),
        ("by an id no master has", "{name = \"Variable Font Origin\"; value = gone;}", "Regular"),
    ] {
        report.check(case, origin(params, &names), want.to_string());
    }
    // A master without a name is Regular, or Italic with an italic angle, and is written without one.
    for (angle, other, want) in [("0", "Black", "Regular"), ("10", "Black Italic", "Italic")] {
        let text = format!(
            "{{\n.formatVersion = 3;\nfamilyName = Unnamed;\nfontMaster = ({{id = thin; metricValues = ({{pos = {angle};}}); name = \"Thin {other}\";}},\n\
             {{id = m01; metricValues = ({{pos = {angle};}});}},\n{{id = black; metricValues = ({{pos = {angle};}}); name = \"{other}\";}});\n\
             glyphs = ();\nmetrics = ({{type = \"italic angle\";}});\nunitsPerEm = 1000;\n}}\n"
        );
        let font = read(&text).unwrap();
        let found = axes::reference_origin(&font).unwrap();
        report.check(want, (found.id.as_str(), font.master_name(found)), ("m01", want));
        report.check("the name stays left out", write(&font).unwrap().matches("name = ").count(), 2);
    }
    report.finish();
}

/// One glyph with `unicode` spelled as given, in format 2 or 3.
fn code_points_of(version: u32, spelling: &str) -> Vec<u32> {
    let head = if version == 2 { "" } else { ".formatVersion = 3;\n" };
    let text = format!(
        "{{\n{head}familyName = Codes;\nfontMaster = (\n{{\nid = m01;\n}}\n);\nglyphs = (\n{{\nglyphname = name;\nlayers = (\n{{\nlayerId = m01;\nwidth = 600;\n}}\n);\n\
         {spelling}\n}}\n);\nunitsPerEm = 1000;\n}}\n"
    );
    read(&text).unwrap_or_else(|e| panic!("{spelling}: {e}")).glyph("name").unwrap().unicodes.clone()
}

/// fontc's `understand_*_unicode*`, glyphsLib's `test_parse_multiple_unicodes`.
#[test]
fn code_points_in_every_spelling() {
    let mut report = Report::default();
    let cases: [(u32, &str, &[u32]); 11] = [
        (2, "unicode = 1234;", &[0x1234]),
        (2, "unicode = \"2044,200D,2215\";", &[0x2044, 0x200D, 0x2215]),
        (2, "unicode = \"00E9\";", &[0xE9]),
        (2, "unicode = 1E10;", &[0x1E10]),
        (2, "unicode = 1F600;", &[0x1F600]),
        (3, "unicode = 182;", &[182]),
        (3, "unicode = (1619,1764);", &[1619, 1764]),
        (3, "unicode = (\n1619,\n1764\n);", &[1619, 1764]),
        (3, "unicode = ( 1619, 1764 );", &[1619, 1764]),
        (3, "unicode = ();", &[]),
        (3, "unicode = \"\";", &[]),
    ];
    for (version, spelling, want) in cases {
        report.check(&format!("version {version}, {spelling:?}"), code_points_of(version, spelling), want.to_vec());
    }
    report.finish();
}

/// fontc's `survive_unquoted_infinity`, glyphsLib's `test_parse_str_infinity`, `_inf` and `_nan` and
/// `test_numeric_instance_name`: words and digits that a number parser would take are names.
#[test]
fn names_that_look_like_numbers() {
    let mut report = Report::default();
    for name in ["infinity", "Infinity", "inf", "nan", "NaN", "1e5", "0x10"] {
        let text = format!(
            "{{\n.formatVersion = 3;\nfamilyName = {name};\nfontMaster = (\n{{\nid = m01;\nname = {name};\n}}\n);\nglyphs = (\n{{\nglyphname = {name};\nlayers = (\n\
             {{\nlayerId = m01;\nwidth = 600;\n}}\n);\n}}\n);\nunitsPerEm = 1000;\n}}\n"
        );
        let font = read(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let got = (font.family_name.as_str(), font.masters[0].name.as_str(), font.glyph(name).is_some());
        report.check(name, got, (name, name, true));
    }
    let font = family("wght", "", &[At("Regular", 55.0, None, None)], &[At("55", 55.0, None, None)]);
    report.check("an instance named 55", font.instances[0].name.as_str(), "55");
    report.finish();
}

/// fontc's `parse_layer_normal`, `parse_layer_reversed` and `parse_layer_fails`.
#[test]
fn bracket_layer_names_of_format_2() {
    let rules = |name: &str| {
        let text = format!(
            "{{\nfamilyName = Brackets;\nfontMaster = (\n{{\nid = m01;\n}}\n);\nglyphs = (\n{{\nglyphname = a;\nlayers = (\n{{\nlayerId = m01;\nwidth = 600;\n}},\n\
             {{\nassociatedMasterId = m01;\nlayerId = L1;\nname = \"{name}\";\nwidth = 600;\n}}\n);\n}}\n);\nunitsPerEm = 1000;\n}}\n"
        );
        read(&text).unwrap().glyph("a").unwrap().layers[1].info.attrs.axis_rules.clone()
    };
    let min = |v: f64| vec![AxisRule { min: Some(v), max: None }];
    let max = |v: f64| vec![AxisRule { min: None, max: Some(v) }];
    let mut report = Report::default();
    for (name, want) in [
        ("[60]", min(60.0)),
        ("Light Extended [ 60 ]", min(60.0)),
        ("]60]", max(60.0)),
        ("Light Extended ] 60 ]", max(60.0)),
        ("[hi]", vec![]),
        ("[45opsz]", vec![]),
        ("Medium [499‹wg]", vec![]),
        ("[39.6]", vec![]),
    ] {
        report.check(name, rules(name), PerAxis::as_read(want));
    }
    report.finish();
}

/// fontc's `parse_axis_rules` and `parse_fractional_axis_rules`: one rule for each axis, bounds
/// with a fraction or written as text. They are written back as they were.
#[test]
fn axis_rules_of_format_3() {
    let mut report = Report::default();
    let rule = |min, max| AxisRule { min, max };
    for (name, written, want) in [
        (
            "both ends, one and none",
            "{\nmax = 400;\n},\n{\nmin = 100;\n},\n{\n}",
            vec![rule(None, Some(400.0)), rule(Some(100.0), None), rule(None, None)],
        ),
        (
            "fractions and text",
            "{\nmax = 39.99;\nmin = 39.6;\n},\n{\nmax = \"60.5\";\nmin = 20;\n}",
            vec![rule(Some(39.6), Some(39.99)), rule(Some(20.0), Some(60.5))],
        ),
    ] {
        let text = format!(
            "{{\n.formatVersion = 3;\nfamilyName = Rules;\nfontMaster = (\n{{\nid = m01;\n}}\n);\nglyphs = (\n{{\nglyphname = a;\nlayers = (\n{{\nlayerId = m01;\nwidth = 600;\n}},\n\
             {{\nassociatedMasterId = m01;\nattr = {{\naxisRules = (\n{written}\n);\n}};\nlayerId = L1;\nwidth = 600;\n}}\n);\n}}\n);\nunitsPerEm = 1000;\n}}\n"
        );
        let font = read(&text).unwrap();
        report.check(name, font.glyph("a").unwrap().layers[1].info.attrs.axis_rules.clone(), PerAxis::as_read(want));
        report.check(&format!("{name}, written back"), write(&font).unwrap().contains(written), true);
    }
    report.finish();
}

/// fontc's `duplicate_custom_params_uses_first_value` and `custom_params_disable`, glyphsLib's
/// `test_apply_instance_data_repeated_params`: the first enabled parameter of a name counts, and
/// one that may repeat gives every value.
#[test]
fn repeated_and_disabled_parameters() {
    let font = family(
        "wght",
        "{disabled = 1; name = fsType; value = (2);}, {name = fsType; value = (3);}, {name = fsType; value = (8);}, {disabled = 1; name = panose; value = (1);},\n\
         {name = \"Rename Glyphs\"; value = (\"a=b\");}, {disabled = 1; name = \"Rename Glyphs\"; value = (\"c=d\");}, {name = \"Rename Glyphs\"; value = (\"e=f\");}",
        &[At("Regular", 1.0, None, None)],
        &[],
    );
    let params = &font.info.params;
    let first =
        |v: &Value| v.as_array().and_then(|a| a.items.first()).map(|v| v.as_str().map_or_else(|| format!("{:?}", v.as_num()), str::to_string));
    let mut report = Report::default();
    report.check("the first enabled one", params.get("fsType").and_then(first), Some(format!("{:?}", Some(Num::Int(3)))));
    report.check("a disabled one alone", params.get("panose").is_some(), false);
    report.check("every enabled one", params.all("Rename Glyphs").filter_map(first).collect::<Vec<_>>(), vec!["a=b".to_string(), "e=f".to_string()]);
    report.finish();
}

/// Format 2 states an instance's third axis under another key than a master's
/// (fontc's `v2_instance_interpolation_custom_third_axis`), and leaves out what is a default.
#[test]
fn locations_of_format_2() {
    let text = "{\ncustomParameters = ({name = Axes; value = ({Name = Weight; Tag = wght;}, {Name = Width; Tag = wdth;}, {Name = \"Optical Size\"; Tag = opsz;});});\n\
         familyName = Third;\nfontMaster = ({customValue = 12; id = m01; weightValue = 400;}, {customValue = 72; id = m02; weight = Bold; weightValue = 700; widthValue = 80;});\n\
         glyphs = ();\ninstances = ({interpolationCustom = 12; interpolationWeight = 400; name = \"Regular Caption\";},\n\
         {interpolationCustom = 72; interpolationWeight = 700; interpolationWidth = 80; name = \"Bold Display\"; weightClass = Bold;}, {name = Plain;});\nunitsPerEm = 1000;\n}\n";
    let font = read(text).unwrap();
    let at = |location: &[f64]| (0..3).map(|i| axes::design_value(location, i)).collect::<Vec<_>>();
    let mut report = Report::default();
    for (case, got, want) in [
        ("the first master", at(&font.masters[0].location.in_order(&font.axes)), [400.0, 100.0, 12.0]),
        ("the second master", at(&font.masters[1].location.in_order(&font.axes)), [700.0, 80.0, 72.0]),
        ("the first instance", at(&font.instances[0].location.in_order(&font.axes)), [400.0, 100.0, 12.0]),
        ("the second instance", at(&font.instances[1].location.in_order(&font.axes)), [700.0, 80.0, 72.0]),
        ("an instance without values", at(&font.instances[2].location.in_order(&font.axes)), [100.0, 100.0, 0.0]),
    ] {
        report.check(case, got, want.to_vec());
    }
    report.check("a class by name", font.instances[1].weight_class.clone(), Some(StyleClass::Name("Bold".into())));
    report.finish();
}
