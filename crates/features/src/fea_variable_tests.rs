#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use glyphcraft_model::PerAxis;
use std::collections::HashMap;
use std::path::Path;

use super::*;

fn oracle_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/variable_syntax")
}

fn axes(font: &str) -> FeatureAxes {
    let text = std::fs::read_to_string(oracle_dir().join(format!("{font}.glyphs"))).unwrap();
    FeatureAxes::from_font(&glyphcraft_io_glyphs::read(&text).unwrap())
}

/// The whole pass as the assembly runs it for the variable font: directives, then the syntax.
fn variable(code: &str, axes: &FeatureAxes) -> Result<String, Vec<String>> {
    let (lowered, _) = crate::lower::lower(code, true).map_err(|d| d.into_iter().map(|d| d.message).collect::<Vec<_>>())?;
    lower_variable_syntax(&lowered, axes, &LowerTarget::Variable).map(|l| l.text).map_err(|e| e.into_iter().map(|e| e.message).collect())
}

fn at(code: &str, axes: &FeatureAxes, location: &[f64]) -> String {
    let (lowered, _) = crate::lower::lower(code, false).unwrap();
    lower_variable_syntax(&lowered, axes, &LowerTarget::Static(location.to_vec())).unwrap().text
}

fn refused(code: &str, axes: &FeatureAxes) -> VariableSyntaxError {
    let errors = lower_variable_syntax(code, axes, &LowerTarget::Variable).unwrap_err();
    errors.into_iter().next().unwrap()
}

/// Lines trimmed, blank lines dropped, runs of white space as one space, `600.0` as `600`, and
/// condition sets renamed in the order they first appear.
fn normalise(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        out.push_str(&line.split_whitespace().collect::<Vec<_>>().join(" "));
        out.push('\n');
    }
    let b = out.as_bytes();
    let mut numbers = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'.' && b.get(i + 1) == Some(&b'0') && i > 0 && b[i - 1].is_ascii_digit() && !b.get(i + 2).is_some_and(u8::is_ascii_digit) {
            i += 2;
            continue;
        }
        numbers.push(b[i] as char);
        i += 1;
    }
    let mut names: HashMap<String, String> = HashMap::new();
    numbers
        .split_inclusive(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map(|piece| {
            let word = piece.trim_end_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
            if word.starts_with("conditionset_") {
                let next = format!("set{}", names.len() + 1);
                let name = names.entry(word.to_string()).or_insert(next).clone();
                format!("{name}{}", &piece[word.len()..])
            } else {
                piece.to_string()
            }
        })
        .collect()
}

#[test]
fn the_synthetic_cases_equal_the_reference_converter() {
    let fonts: HashMap<&str, FeatureAxes> = [("mapped", axes("mapped")), ("plain", axes("plain"))].into_iter().collect();
    let mut cases: Vec<_> = std::fs::read_dir(oracle_dir().join("cases")).unwrap().map(|e| e.unwrap().path()).collect();
    cases.sort();
    assert!(cases.len() >= 30, "{} cases", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let code = std::fs::read_to_string(case).unwrap();
        let font = code.lines().next().unwrap().trim_start_matches("# font:").trim();
        let expected = std::fs::read_to_string(oracle_dir().join("expected").join(case.file_name().unwrap())).unwrap();
        match variable(&code, &fonts[font]) {
            Ok(got) if normalise(&got) == normalise(&expected) => {}
            Ok(got) => failures.push(format!("{}:\n--- ours\n{}--- reference\n{}", case.display(), normalise(&got), normalise(&expected))),
            Err(e) => failures.push(format!("{}: refused: {e:?}", case.display())),
        }
    }
    assert!(failures.is_empty(), "{} of {} cases differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

#[test]
fn a_condition_inside_a_lookup_is_refused() {
    let code = "feature rvrn {\nlookup one {\ncondition 150 < wght;\nsub a by b;\n} one;\n} rvrn;";
    let e = refused(code, &axes("mapped"));
    assert!(e.message.contains("inside a lookup block"), "{}", e.message);
    assert_eq!(&code[e.offset..e.offset + e.len], "condition 150 < wght;");
}

#[test]
fn a_condition_outside_a_feature_block_is_refused() {
    let e = refused("condition 150 < wght;\nsub a by b;\nfeature liga { sub f i by fi; } liga;", &axes("mapped"));
    assert!(e.message.contains("inside a feature block"), "{}", e.message);
    assert_eq!(e.offset, 0);
}

#[test]
fn an_unknown_axis_is_refused() {
    let e = refused("feature rvrn {\ncondition 150 < slnt;\nsub a by b;\n} rvrn;", &axes("mapped"));
    assert!(e.message.contains("unknown axis `slnt`") && e.message.contains("`wght`"), "{}", e.message);
    let e = refused("feature kern {\npos a b 10 (ital:1) 20;\n} kern;", &axes("plain"));
    assert!(e.message.contains("unknown axis `ital`"), "{}", e.message);
    let e =
        lower_variable_syntax("feature kern { pos a b 10 (wght:700) 20; } kern;", &FeatureAxes::default(), &LowerTarget::Static(vec![])).unwrap_err();
    assert!(e[0].message.contains("the font has no axes"), "{}", e[0].message);
}

#[test]
fn a_repeated_axis_is_refused() {
    let e = refused("feature rvrn {\ncondition 50 < wght, wght < 200;\nsub a by b;\n} rvrn;", &axes("mapped"));
    assert!(e.message.contains("gives axis `wght` twice"), "{}", e.message);
    let e = refused("feature kern {\npos a b 10 (wght:220 wght:20) 20;\n} kern;", &axes("mapped"));
    assert!(e.message.contains("twice"), "{}", e.message);
}

#[test]
fn a_malformed_range_or_value_is_refused() {
    let m = axes("mapped");
    for range in ["wght", "150 < wght <", "150 wght", "< wght < 200", "150 < wght < 200 < 300"] {
        let e = refused(&format!("feature rvrn {{\ncondition {range};\nsub a by b;\n}} rvrn;"), &m);
        assert!(e.message.contains("invalid condition axis range"), "{range}: {}", e.message);
    }
    let e = refused("feature kern {\npos a <10 0 (wght:220) 20 0 0 0>;\n} kern;", &m);
    assert!(e.message.contains("invalid variable value record"), "{}", e.message);
    let e = refused("feature kern {\npos a 10 (wght:220) 99999999999999999999;\n} kern;", &m);
    assert!(e.message.contains("out of range"), "{}", e.message);
}

#[test]
fn an_inverted_condition_is_dropped_with_a_warning() {
    let lowered =
        lower_variable_syntax("feature rvrn {\ncondition 200 < wght < 100;\nsub a by b;\n} rvrn;", &axes("mapped"), &LowerTarget::Variable).unwrap();
    assert!(!lowered.text.contains("variation"), "{}", lowered.text);
    assert_eq!(lowered.warnings.len(), 1);
}

#[test]
fn static_targets_get_the_values_and_rules_of_their_location() {
    // featureCode.mm.staticVersusVariable, featureCode.conditionLowerInclusive
    let plain = axes("plain");
    let code = "feature kern {\npos a a 8 (wght:700) 14;\npos a <10 0 20 0 (wght:900) 30 0 40 0>;\n} kern;";
    assert!(at(code, &plain, &[400.0]).contains("pos a a 8;\npos a <10 0 20 0>;"), "{}", at(code, &plain, &[400.0]));
    assert!(at(code, &plain, &[700.0]).contains("pos a a 14;\npos a <22 0 32 0>;"));
    assert!(at(code, &plain, &[550.0]).contains("pos a a 11;"));
    // Below the default nothing is stated, so the default value holds.
    assert!(at(code, &plain, &[100.0]).contains("pos a a 8;"));

    let conditional = "feature rvrn {\nsub x by x.always;\ncondition 600 < wght < 800;\nsub a by a.bold;\ncondition;\nsub y by y.always;\n} rvrn;";
    let kept = |location: f64| at(conditional, &plain, &[location]).contains("a.bold");
    assert!(kept(600.0), "the lower limit is inclusive");
    assert!(kept(700.0));
    assert!(!kept(800.0), "the upper limit is strict");
    assert!(!kept(400.0));
    let text = at(conditional, &plain, &[400.0]);
    assert!(text.contains("x.always") && text.contains("y.always") && !text.contains("condition"), "{text}");
}

#[test]
fn condition_sets_are_shared_across_texts_of_one_assembly() {
    let mut syntax = VariableSyntax::new(axes("mapped"), LowerTarget::Variable);
    let one = syntax.lower("feature rvrn {\ncondition 150 < wght;\nsub a by b;\n} rvrn;").unwrap().text;
    let two = syntax.lower("feature calt {\ncondition 150 < wght;\nsub c by d;\n} calt;").unwrap().text;
    let three = syntax.lower("feature salt {\ncondition wdth < 80;\nsub e by f;\n} salt;").unwrap().text;
    assert!(one.contains("conditionset conditionset_1 {"));
    assert!(!two.contains("conditionset conditionset") && two.contains("variation calt conditionset_1 {"), "{two}");
    assert!(three.contains("conditionset conditionset_2 {"), "{three}");
}

#[test]
fn the_map_points_into_the_input() {
    let code = "feature kern {\npos a b 10 (wght:220) 20;\n} kern;\nfeature rvrn {\ncondition 150 < wght;\nsub dollar by dollar.bold;\n} rvrn;";
    let lowered = lower_variable_syntax(code, &axes("mapped"), &LowerTarget::Variable).unwrap();
    let out = lowered.text.find("dollar.bold").unwrap();
    let back = lowered.map.source_offset(out);
    assert_eq!(&code[back..back + 11], "dollar.bold");
    let out = lowered.text.find("pos a b").unwrap();
    assert_eq!(&code[lowered.map.source_offset(out)..][..7], "pos a b");
}

#[test]
fn text_without_the_syntax_is_unchanged() {
    let code = "feature liga {\nsub f i by fi; # (wght:700) 1\nsub a.condition by b;\n} liga;";
    let lowered = lower_variable_syntax(code, &axes("mapped"), &LowerTarget::Variable).unwrap();
    assert_eq!(lowered.text, code);
    assert!(lowered.map.is_identity());
}

#[test]
fn truncated_and_odd_text_never_panics() {
    let m = axes("mapped");
    let mut samples: Vec<String> = Vec::new();
    for case in std::fs::read_dir(oracle_dir().join("cases")).unwrap() {
        samples.push(std::fs::read_to_string(case.unwrap().path()).unwrap());
    }
    samples.push("feature rvrn { condition 1 < wght; { { { } rvrn; condition".into());
    samples.push(format!("feature rvrn {{ {} condition 1 < wght; }} rvrn;", "{".repeat(200)));
    samples.push("pos a 1 (wght:1 (wdth:2) 3 <anchor (wght:1) 1 <<>>> \"(wght:1) 2".into());
    samples.push("feature aaaa{condition;condition , ;condition 1<wght<2,3<wdth;}aaaa;".into());
    samples.push("pos a -99999999999999999999999 (wght:-0.0000000001) 1e5 (opsz:99999999999) 9;".into());
    samples.push("é feature ŵght { condition 1 < wght; sub é by ë; } ŵght; (wght:12) 1 (wght:3) 2".into());
    for text in &samples {
        for end in (0..=text.len()).filter(|e| text.is_char_boundary(*e)) {
            let piece = &text[..end];
            let _ = lower_variable_syntax(piece, &m, &LowerTarget::Variable);
            let _ = lower_variable_syntax(piece, &m, &LowerTarget::Static(vec![150.0, 70.0, 40.0]));
            let _ = lower_variable_syntax(piece, &FeatureAxes::default(), &LowerTarget::Static(vec![]));
        }
    }
}

#[test]
fn many_overlapping_conditions_stay_within_the_limits() {
    let mut code = String::from("feature rvrn {\n");
    for i in 0..MAX_CONDITIONS {
        code.push_str(&format!("condition {} < wght < {}, {} < wdth;\nsub g{i} by g{i}.alt;\n", 20 + i, 220 - i, 60 + i % 30));
    }
    code.push_str("} rvrn;");
    // Either lowered or refused with a message; never unbounded.
    match lower_variable_syntax(&code, &axes("mapped"), &LowerTarget::Variable) {
        Ok(l) => assert!(l.text.len() <= MAX_CODE_BYTES),
        Err(e) => assert!(!e[0].message.is_empty()),
    }
    let mut over = String::from("feature rvrn {\n");
    for i in 0..=MAX_CONDITIONS {
        over.push_str(&format!("condition {} < wght;\nsub a by b{i};\n", 20 + i));
    }
    over.push_str("} rvrn;");
    assert!(refused(&over, &axes("mapped")).message.contains("more than"));
}

#[test]
fn an_unclosed_group_in_a_long_value_record_is_refused_quickly() {
    // Each `(` used to search the rest of the record for `)` again: quadratic in its length.
    let code = format!("feature kern {{\npos a b <{}wght:1>;\n}} kern;", "(".repeat(4 << 20));
    let errors = lower_variable_syntax(&code, &axes("plain"), &LowerTarget::Variable).unwrap_err();
    assert!(errors[0].message.contains("longer than"), "{}", errors[0].message);
    let text = format!("1 {}wght:1", "(".repeat(1 << 20));
    assert_eq!(tokens(&text).len(), 2);
}

#[test]
fn a_condition_over_part_of_a_wide_axis_stays_a_condition() {
    let axis = FeatureAxis {
        tag: "XXXX".into(),
        name: "Wide".into(),
        internal: AxisRange { minimum: -10.0, default: 0.0, maximum: 10.0 },
        external: AxisRange { minimum: -10.0, default: 0.0, maximum: 10.0 },
        map: Vec::new(),
    };
    let wide = FeatureAxes { axes: vec![axis], masters: Vec::new(), part: None };
    let text = variable("feature rvrn {\ncondition -1 < XXXX < 1;\nsub a by b;\n} rvrn;", &wide).unwrap();
    assert!(text.contains("XXXX -1 1;") && text.contains("variation rvrn conditionset_1"), "{text}");
    // A condition over the whole axis constrains nothing: its rules join the feature.
    let text = variable("feature rvrn {\ncondition -10 < XXXX < 10;\nsub a by b;\n} rvrn;", &wide).unwrap();
    assert!(!text.contains("variation") && text.contains("sub a by b;"), "{text}");
}

#[test]
fn static_values_with_two_values_at_one_location_take_the_later() {
    let plain = axes("plain");
    // At the origin, and twice past the axis's end (both normalise to 1).
    assert!(at("pos a a 5 (wght:400) 6;", &plain, &[400.0]).contains("pos a a 6;"));
    assert!(at("pos a a 5 (wght:950) 7 (wght:990) 9;", &plain, &[900.0]).contains("pos a a 9;"));
}

#[test]
fn a_glyph_named_condition_is_no_statement() {
    let plain = axes("plain");
    let code = "feature liga {\nsub condition by a;\nsub \\condition by b;\n} liga;";
    assert_eq!(at(code, &plain, &[400.0]), code);
    assert_eq!(variable(code, &plain).unwrap(), code);
    let mixed = "feature liga {\nsub condition by a;\ncondition 600 < wght;\nsub b by c;\n} liga;";
    assert!(!at(mixed, &plain, &[400.0]).contains("sub b by c"));
    assert!(at(mixed, &plain, &[700.0]).contains("sub condition by a;"));
}

#[test]
fn masters_missing_number_values_read_zero() {
    use std::sync::Arc;

    use glyphcraft_model::{Axis, Master, NumberDef};
    let mut font = Font::new("Numbers");
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    font.numbers = vec![NumberDef { name: "gap".into(), ..Default::default() }, NumberDef { name: "kern".into(), ..Default::default() }].into();
    font.masters = Arc::new(vec![
        Master {
            id: "a".into(),
            name: "A".into(),
            location: PerAxis::as_read(vec![100.0]),
            number_values: glyphcraft_model::Keyed::as_read(vec![10.0]),
            ..Master::default()
        },
        Master {
            id: "b".into(),
            name: "B".into(),
            location: PerAxis::as_read(vec![900.0]),
            number_values: glyphcraft_model::Keyed::as_read(vec![30.0, 4.0]),
            ..Master::default()
        },
    ]);
    let axes = FeatureAxes::from_font(&font);
    assert_eq!(axes.masters[0].numbers, vec![("gap".to_string(), 10.0), ("kern".to_string(), 0.0)]);
    assert_eq!(axes.masters[1].numbers, vec![("gap".to_string(), 30.0), ("kern".to_string(), 4.0)]);
}

/// P12.layout.1: the standard variable syntax stays as written beside the reference's own.
#[test]
fn standard_locations_beside_the_reference_syntax_are_kept() {
    let plain = axes("plain");
    let tag = plain.axes[0].tag.clone();
    for record in [
        format!("<anchor (<120 20> {tag}=900:<140 60>)>"),
        format!("<anchor (120 {tag}=1n:140) 20>"),
        format!("<anchor (120 {tag}=0.5n+:140 {tag}=1n:140) 20>"),
        "<anchor (<120 20> @bold:<140 60>)>".to_string(),
        "<0 0 (10 @bold:30) 0>".to_string(),
        format!("<0 0 (10 {tag}=600d-:30) 0>"),
    ] {
        // The second rule makes the pass read the whole text.
        let code = format!("pos a {record};\npos b 5 ({tag}:900) 7;");
        let lowered = variable(&code, &plain).unwrap_or_else(|e| panic!("{record}: {e:?}"));
        assert!(lowered.contains(&record) && !lowered.contains(&format!("({tag}:900)")), "{lowered}");
    }
}

#[test]
fn an_axis_is_found_where_feature_code_names_axes() {
    for code in [
        "condition 90 < wdth < 100;\nsub a by b;",
        "sub b by a;\ncondition 600 < wght, wdth < 90;",
        "pos a b 5 (wdth:75) 6;",
        "pos a b (wdth=75:10 wdth=100:20);",
        "pos a b (wght=400,wdth = 75:10 wght=400,wdth=100:20);",
        "conditionset narrow {\n    wght 600 900;\n    wdth 75 90;\n} narrow;",
        "table STAT {\n    DesignAxis wdth 0 { name \"Width\"; };\n} STAT;",
        "table STAT {\n    AxisValue { location wdth 75; name \"Narrow\"; };\n} STAT;",
    ] {
        assert!(names_axis(code, "wdth"), "{code}");
        assert!(!names_axis(code, "opsz"), "{code}");
    }
    for code in [
        "# condition 90 < wdth;\nsub a by b;",
        "sub wdth by a;",
        "pos wdth 20;",
        "pos wdth b -10;",
        "@wdth = [a b];",
        "sub wdth.alt by wdth;",
        "feature wdth {\nsub a by b;\n} wdth;",
        "name \"wdth=75\";",
        "condition 90 < wdthx;",
        "",
    ] {
        assert!(!names_axis(code, "wdth"), "{code}");
    }
    assert!(!names_axis("pos a 5 (wght:400) 6;", ""));
    assert!(names_axis("pos a 5 (abc:400) 6;", "abc "), "a short tag is written without its padding");
}

#[test]
fn a_static_value_on_an_axis_whose_internal_values_fall() {
    // Axis Mappings 300 -> 100, 700 -> 50.
    let axis = FeatureAxis {
        tag: "wght".into(),
        name: "Weight".into(),
        internal: AxisRange { minimum: 100.0, default: 100.0, maximum: 50.0 },
        external: AxisRange { minimum: 300.0, default: 300.0, maximum: 700.0 },
        map: vec![(300.0, 100.0), (700.0, 50.0)],
    };
    let axes = FeatureAxes { axes: vec![axis], masters: Vec::new(), part: None };
    let code = "feature kern { pos a b 10 (wght:50) 20; } kern;";
    for (place, value) in [(100.0, "10"), (75.0, "15"), (50.0, "20"), (40.0, "20")] {
        let text = at(code, &axes, &[place]);
        assert!(text.contains(&format!("pos a b {value};")), "at {place}: {text}");
    }
}

#[test]
fn a_lookup_in_rules_of_several_regions_is_defined_once() {
    // The two conditions overlap, so the rules of each go into two variation blocks.
    let code = "feature rvrn {\ncondition 100 < wght;\nlookup bold {\nsub a by a.bold;\n} bold;\nsub b by b.bold;\ncondition 60 < wdth < 80;\nsub c by c.narrow;\n} rvrn;";
    let text = variable(code, &axes("mapped")).unwrap();
    assert_eq!(text.matches("lookup bold {").count(), 1, "{text}");
    assert_eq!(text.matches("lookup bold;").count(), 1, "{text}");
    assert!(text.find("lookup bold {").unwrap() < text.find("lookup bold;").unwrap(), "{text}");
    assert_eq!(text.matches("sub b by b.bold;").count(), 2, "{text}");
}

#[test]
fn a_condition_past_the_axis_ends_is_cut_to_the_axis() {
    // `plain` runs from 100 to 900.
    let plain = axes("plain");
    let of = |range: &str| {
        lower_variable_syntax(&format!("feature rvrn {{\ncondition {range};\nsub a by b;\n}} rvrn;"), &plain, &LowerTarget::Variable).unwrap()
    };
    assert!(of("600 < wght < 1000").text.contains("wght 600 900;"), "{}", of("600 < wght < 1000").text);
    assert!(of("0 < wght < 600").text.contains("wght 100 600;"), "{}", of("0 < wght < 600").text);
    // Nothing is left of the axis: the rules never apply.
    let never = of("1000 < wght");
    assert!(!never.text.contains("sub a by b") && never.warnings.len() == 1, "{}", never.text);
}

/// The external range of a condition's limits, and the external coordinate of a variable value's place, on every kind of map.
#[test]
fn limits_and_places_are_read_through_every_axis_map() {
    let axis = |map: &[(f64, f64)], (minimum, default, maximum): (f64, f64, f64)| {
        let m = Mapping::new(map.to_vec(), default);
        FeatureAxis {
            tag: "wght".into(),
            name: "Weight".into(),
            internal: AxisRange { minimum: m.to_design(minimum), default: m.to_design(default), maximum: m.to_design(maximum) },
            external: AxisRange { minimum, default, maximum },
            map: map.to_vec(),
        }
    };
    let rising = [(400.0, 40.0), (800.0, 160.0)];
    let falling = [(400.0, 160.0), (800.0, 40.0)];
    let flat_low = [(300.0, 40.0), (400.0, 40.0), (800.0, 160.0)];
    let flat_high = [(300.0, 40.0), (700.0, 160.0), (800.0, 160.0)];
    let flat_inside = [(100.0, 20.0), (300.0, 60.0), (500.0, 60.0), (700.0, 100.0)];
    let falling_low = [(300.0, 160.0), (400.0, 160.0), (800.0, 40.0)];
    let falling_high = [(300.0, 160.0), (700.0, 40.0), (800.0, 40.0)];
    let falling_inside = [(100.0, 100.0), (300.0, 60.0), (500.0, 60.0), (700.0, 20.0)];
    let ends = (400.0, 400.0, 800.0);
    type Ranges<'a> = &'a [((Option<f64>, Option<f64>), (f64, f64))];
    // The map, the user range, conditions with their range (inverted: never), and places.
    type Case<'a> = (&'a [(f64, f64)], (f64, f64, f64), Ranges<'a>, &'a [(f64, f64)]);
    let cases: [Case<'_>; 9] = [
        (
            &[],
            ends,
            &[
                ((Some(600.0), None), (600.0, 800.0)),
                ((None, Some(600.0)), (400.0, 600.0)),
                ((Some(500.0), Some(600.0)), (500.0, 600.0)),
                ((Some(900.0), None), (900.0, 800.0)),
                ((Some(100.0), Some(900.0)), (400.0, 800.0)),
            ],
            &[(400.0, 400.0), (600.0, 600.0), (900.0, 900.0)],
        ),
        (
            &rising,
            ends,
            &[
                ((Some(100.0), None), (600.0, 800.0)),
                ((None, Some(100.0)), (400.0, 600.0)),
                ((Some(70.0), Some(100.0)), (500.0, 600.0)),
                ((Some(100.0), Some(70.0)), (600.0, 500.0)),
                ((None, Some(30.0)), (400.0, 390.0)),
            ],
            &[(40.0, 400.0), (100.0, 600.0), (170.0, 810.0)],
        ),
        (
            &falling,
            ends,
            &[
                ((Some(100.0), None), (400.0, 600.0)),
                ((None, Some(100.0)), (600.0, 800.0)),
                ((Some(70.0), Some(100.0)), (600.0, 700.0)),
                ((Some(100.0), Some(70.0)), (700.0, 600.0)),
                ((None, Some(30.0)), (810.0, 800.0)),
                ((Some(170.0), None), (400.0, 390.0)),
                ((Some(30.0), Some(170.0)), (400.0, 800.0)),
            ],
            &[(160.0, 400.0), (100.0, 600.0), (40.0, 800.0)],
        ),
        (
            &flat_low,
            (350.0, 350.0, 800.0),
            &[((None, Some(40.0)), (350.0, 400.0)), ((Some(40.0), None), (350.0, 800.0)), ((None, Some(30.0)), (350.0, 290.0))],
            &[(40.0, 350.0), (100.0, 600.0)],
        ),
        (
            &flat_high,
            (300.0, 750.0, 750.0),
            &[((Some(160.0), None), (700.0, 750.0)), ((None, Some(160.0)), (300.0, 750.0))],
            &[(160.0, 750.0), (100.0, 500.0)],
        ),
        (
            &flat_inside,
            (100.0, 400.0, 700.0),
            &[((Some(60.0), None), (300.0, 700.0)), ((None, Some(60.0)), (100.0, 500.0)), ((Some(60.0), Some(60.0)), (300.0, 500.0))],
            &[(60.0, 400.0), (40.0, 200.0), (80.0, 600.0)],
        ),
        (
            &falling_low,
            (350.0, 350.0, 800.0),
            &[((Some(160.0), None), (350.0, 400.0)), ((None, Some(160.0)), (350.0, 800.0))],
            &[(160.0, 350.0), (100.0, 600.0)],
        ),
        (
            &falling_high,
            (300.0, 750.0, 750.0),
            &[((None, Some(40.0)), (700.0, 750.0)), ((Some(40.0), None), (300.0, 750.0))],
            &[(40.0, 750.0), (100.0, 500.0)],
        ),
        (
            &falling_inside,
            (100.0, 400.0, 700.0),
            &[((Some(60.0), None), (100.0, 500.0)), ((None, Some(60.0)), (300.0, 700.0))],
            &[(60.0, 400.0), (80.0, 200.0), (40.0, 600.0)],
        ),
    ];
    for (map, range, conditions, places) in cases {
        let axis = axis(map, range);
        for ((low, high), expected) in conditions {
            assert_eq!(axis.external_range(*low, *high), *expected, "{map:?} in {range:?}: {low:?} < wght < {high:?}");
        }
        for (internal, external) in places {
            assert_eq!(axis.to_external(*internal), *external, "{map:?} in {range:?}: a place at {internal}");
        }
    }
}

#[test]
fn a_carriage_return_ends_a_comment() {
    let plain = axes("plain");
    assert_eq!(at("# note\rpos a a 8 (wght:700) 14;", &plain, &[700.0]), "# note\rpos a a 14;");
}

// ── The variable font against the static font at each location ──────────────────────────────

use glyphcraft_fea::{CompileRequest, GlyphOrder, Tag, VirtualFiles};

const GLYPHS: [&str; 7] = [".notdef", "a", "b", "c", "d", "e", "f"];
const SYSTEMS: &str = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\n";

/// One axis, `wght` 400 to 900.
struct Wght(Vec<glyphcraft_fea::Axis>);

impl Wght {
    fn new() -> Self {
        let axis = glyphcraft_fea::Axis {
            tag: Tag::new(b"wght"),
            name: "Weight".into(),
            min: 400.0,
            default: 400.0,
            max: 900.0,
            hidden: false,
            mapping: Vec::new(),
        };
        Self(vec![axis])
    }
}

impl glyphcraft_fea::FeaVariations for Wght {
    fn axes(&self) -> &[glyphcraft_fea::Axis] {
        &self.0
    }
    fn master_locations(&self) -> &[glyphcraft_fea::Location] {
        &[]
    }
    fn number_value(&self, _: &str, _: &glyphcraft_fea::Location) -> Option<f64> {
        None
    }
    fn resolve(&self, _: &[(glyphcraft_fea::Location, f64)]) -> Result<glyphcraft_fea::Metric, String> {
        Err("no variable values here".into())
    }
}

fn weight() -> FeatureAxes {
    let range = AxisRange { minimum: 400.0, default: 400.0, maximum: 900.0 };
    let axis = FeatureAxis { tag: "wght".into(), name: "Weight".into(), internal: range, external: range, map: Vec::new() };
    FeatureAxes { axes: vec![axis], masters: Vec::new(), part: None }
}

/// The `GSUB` table of `code`, for the variable font or one without axes.
fn gsub(code: &str, variable: bool, generated: Option<&glyphcraft_fea::GeneratedLookups>) -> Vec<u8> {
    let files = VirtualFiles::new("features.fea", code).unwrap();
    let order = GlyphOrder::new(GLYPHS.iter().map(|g| g.to_string()).collect()).unwrap();
    let axes = Wght::new();
    let mut request = CompileRequest::new(&files, &order);
    request.variations = variable.then_some(&axes as &dyn glyphcraft_fea::FeaVariations);
    request.generated = generated;
    glyphcraft_fea::compile(&request).unwrap_or_else(|d| panic!("{code}\n{d:?}")).gsub.unwrap_or_default()
}

fn u16_at(b: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([b[at], b[at + 1]]))
}

fn u32_at(b: &[u8], at: usize) -> usize {
    (u16_at(b, at) << 16) | u16_at(b, at + 2)
}

/// The tag records of a script list, a script or a feature list: tag and offset from `base`.
fn records(b: &[u8], base: usize, count_at: usize) -> Vec<([u8; 4], usize)> {
    (0..u16_at(b, count_at))
        .map(|i| {
            let at = count_at + 2 + 6 * i;
            ([b[at], b[at + 1], b[at + 2], b[at + 3]], base + u16_at(b, at + 4))
        })
        .collect()
}

/// The glyphs of the coverage table at `at`, in coverage order.
fn coverage(b: &[u8], at: usize) -> Vec<usize> {
    let count = u16_at(b, at + 2);
    match u16_at(b, at) {
        1 => (0..count).map(|i| u16_at(b, at + 4 + 2 * i)).collect(),
        _ => (0..count).flat_map(|i| u16_at(b, at + 4 + 6 * i)..=u16_at(b, at + 6 + 6 * i)).collect(),
    }
}

/// The offset of the feature table a shaper takes for feature `index` at the normalized weight
/// `at` (in 1/16384), by the first feature variation record that holds there.
fn feature_at(b: &[u8], index: usize, plain: usize, at: i16) -> usize {
    if u16_at(b, 2) == 0 || u32_at(b, 10) == 0 {
        return plain;
    }
    let base = u32_at(b, 10);
    for n in 0..u32_at(b, base + 4) {
        let set = u32_at(b, base + 8 + 8 * n);
        let holds = set == 0
            || (0..u16_at(b, base + set)).all(|i| {
                let condition = base + set + u32_at(b, base + set + 2 + 4 * i);
                let bound = |o: usize| u16_at(b, condition + o) as u16 as i16;
                bound(4) <= at && at <= bound(6)
            });
        if holds {
            let table = base + u32_at(b, base + 12 + 8 * n);
            let found = (0..u16_at(b, table + 4)).find(|i| u16_at(b, table + 6 + 6 * i) == index);
            return found.map_or(plain, |i| table + u32_at(b, table + 8 + 6 * i));
        }
    }
    plain
}

/// The offsets of the lookups a shaper has at `at` for the features of a language system, as it
/// finds the system: the script or `DFLT`, the language or the default one.
fn lookups_at(b: &[u8], script: &[u8; 4], language: &[u8; 4], at: i16) -> Vec<usize> {
    let lookup = |index: usize| u16_at(b, 8) + u16_at(b, u16_at(b, 8) + 2 + 2 * index);
    lookup_numbers_at(b, script, language, at).into_iter().map(lookup).collect()
}

/// The numbers of those lookups in the lookup list, which give the order a shaper applies them in.
fn lookup_numbers_at(b: &[u8], script: &[u8; 4], language: &[u8; 4], at: i16) -> Vec<usize> {
    let mut out = Vec::new();
    if b.is_empty() {
        return out;
    }
    let (scripts, features) = (u16_at(b, 4), u16_at(b, 6));
    let listed = records(b, scripts, scripts);
    let Some((_, table)) = listed.iter().find(|r| r.0 == *script).or_else(|| listed.iter().find(|r| r.0 == *b"DFLT")) else { return out };
    let languages = records(b, *table, table + 2);
    let default = Some(u16_at(b, *table)).filter(|o| *o != 0).map(|o| table + o);
    let Some(system) = languages.iter().find(|r| r.0 == *language).map(|r| r.1).or(default) else { return out };
    let features = records(b, features, features);
    for i in 0..u16_at(b, system + 4) {
        let index = u16_at(b, system + 6 + 2 * i);
        let feature = feature_at(b, index, features[index].1, at);
        for j in 0..u16_at(b, feature + 2) {
            out.push(u16_at(b, feature + 4 + 2 * j));
        }
    }
    out
}

/// The `(lookup flags, glyph, substitute)` of the single substitutions a shaper has at `at` for a
/// language system of a `GSUB` table.
fn rules(b: &[u8], script: &[u8; 4], language: &[u8; 4], at: i16) -> std::collections::BTreeSet<(usize, usize, usize)> {
    single_substitutions(b, lookups_at(b, script, language, at))
}

/// What [`rules`] gives, for the lookups at the offsets `lookups`.
fn single_substitutions(b: &[u8], lookups: Vec<usize>) -> std::collections::BTreeSet<(usize, usize, usize)> {
    let mut out = std::collections::BTreeSet::new();
    for lookup in lookups {
        assert_eq!(u16_at(b, lookup), 1, "a single substitution");
        for k in 0..u16_at(b, lookup + 4) {
            let subtable = lookup + u16_at(b, lookup + 6 + 2 * k);
            for (n, glyph) in coverage(b, subtable + u16_at(b, subtable + 2)).into_iter().enumerate() {
                let to = match u16_at(b, subtable) {
                    1 => (glyph + u16_at(b, subtable + 4)) & 0xFFFF,
                    _ => u16_at(b, subtable + 6 + 2 * n),
                };
                out.insert((u16_at(b, lookup + 2), glyph, to));
            }
        }
    }
    out
}

/// How far the single adjustments of a `GPOS` table move each glyph's advance in all at `at`, for a
/// language system.
fn advances(b: &[u8], script: &[u8; 4], language: &[u8; 4], at: i16) -> std::collections::BTreeMap<usize, usize> {
    let mut out = std::collections::BTreeMap::new();
    for lookup in lookups_at(b, script, language, at) {
        assert_eq!(u16_at(b, lookup), 1, "a single adjustment");
        for k in 0..u16_at(b, lookup + 4) {
            let subtable = lookup + u16_at(b, lookup + 6 + 2 * k);
            assert_eq!(u16_at(b, subtable + 4), 4, "an x advance alone");
            for (n, glyph) in coverage(b, subtable + u16_at(b, subtable + 2)).into_iter().enumerate() {
                let advance = match u16_at(b, subtable) {
                    1 => u16_at(b, subtable + 6),
                    _ => u16_at(b, subtable + 8 + 2 * n),
                };
                *out.entry(glyph).or_default() += advance;
            }
        }
    }
    out
}

/// The normalized weight of `wght`, in 1/16384.
fn normalized(wght: f64) -> i16 {
    ((wght - 400.0) / 500.0 * 16384.0).round() as i16
}

/// At each weight the variable font of `body` has, for each language system, the rules and flags of
/// the static font at that weight.
#[test]
fn the_variable_font_has_the_rules_of_the_static_font_at_each_location() {
    let bodies = [
        "sub a by b; condition 600 < wght; sub c by d;",
        // A condition behind a language, ahead of one, and around one.
        "script latn; language TRK; sub a by b; condition 600 < wght; sub c by d;",
        "script latn; condition 600 < wght; sub c by d; condition; language TRK; sub a by b;",
        "script latn; condition 600 < wght; sub c by d; condition; sub a by b; language TRK; sub e by f;",
        "sub e by f; script latn; condition 600 < wght; sub c by d; language TRK; sub a by b;",
        // Lookup flags before and inside a condition.
        "lookupflag IgnoreMarks; sub a by b; condition 600 < wght; sub c by d;",
        "sub a by b; condition 600 < wght; lookupflag IgnoreMarks; sub c by d;",
        "sub a by b; condition 600 < wght; lookupflag IgnoreMarks; sub c by d; lookupflag 0; condition; sub e by f;",
        "script latn; language TRK; lookupflag IgnoreMarks; sub a by b; condition 600 < wght; sub c by d;",
        // A condition over the whole axis, with several languages.
        "script latn; sub e by f; condition 400 < wght; language AZE TRK; lookupflag IgnoreMarks; sub a by b;",
        // Several languages in one statement ahead of a condition.
        "script latn; language AZE TRK; lookupflag IgnoreMarks; sub a by b; condition 600 < wght; sub c by d;",
        // Two conditions.
        "script latn; language TRK; sub a by b; condition 500 < wght; sub c by d; condition 600 < wght; sub e by f;",
    ];
    let axes = weight();
    for body in bodies {
        let code = format!("{SYSTEMS}feature ccmp {{ {body} }} ccmp;");
        let varied = gsub(&variable(&code, &axes).unwrap_or_else(|e| panic!("{code}\n{e:?}")), true, None);
        for wght in [450.0, 550.0, 700.0, 850.0] {
            let plain = gsub(&at(&code, &axes, &[wght]), false, None);
            for (script, language) in [(b"DFLT", b"dflt"), (b"latn", b"dflt"), (b"latn", b"AZE "), (b"latn", b"TRK ")] {
                assert_eq!(rules(&varied, script, language, normalized(wght)), rules(&plain, script, language, 0), "{body} at {wght}: {language:?}");
            }
        }
    }
}

#[test]
fn what_a_variation_block_cannot_say_is_refused_with_the_feature_and_condition() {
    let bodies = [
        "sub a by b; condition 600 < wght; lookupflag IgnoreMarks; sub c by d; condition; sub e by f;",
        "script latn; sub e by f; condition 600 < wght; language TRK; sub a by b; condition; sub c by d;",
        "script latn; sub e by f; condition 600 < wght; language TRK exclude_dflt; sub a by b;",
        "lookupflag IgnoreMarks; condition 600 < wght; lookupflag 0; sub a by b; condition 700 < wght; sub c by d;",
        // The condition's language leaves out the default rules that the ordinary one has taken.
        "script latn; sub e by f; language TRK; condition 600 < wght; language TRK exclude_dflt; sub a by b;",
        // Included rules follow: they have the condition's flags only where it holds.
        "sub a by b; condition 600 < wght; lookupflag IgnoreMarks; sub c by d; condition; include(more.fea);",
        "sub a by b; condition 600 < wght; lookupflag IgnoreMarks; sub c by d; condition; include (more.fea)",
    ];
    for body in bodies {
        let errors = variable(&format!("{SYSTEMS}feature ccmp {{ {body} }} ccmp;"), &weight()).unwrap_err();
        assert!(errors[0].contains("feature `ccmp`") && errors[0].contains("`condition 600 < wght;`"), "{body}: {errors:?}");
    }
}

/// Generated substitutions and `variation` blocks both apply wherever their conditions hold.
#[test]
fn generated_substitutions_keep_the_lookups_of_variation_blocks() {
    use glyphcraft_fea::{Condition, FeatureVariation, GeneratedLookups, GlyphId16};
    let wght = Tag::new(b"wght");
    // (the feature of the generated substitution, where it starts normalized, where the block does in user units)
    for (tag, generated_from, block_from) in
        [(b"rvrn", 0.5, 650.0), (b"rclt", 0.5, 650.0), (b"rvrn", 0.5, 525.0), (b"rvrn", 0.25, 650.0), (b"rclt", 0.25, 650.0)]
    {
        let generated = GeneratedLookups {
            feature_variations: vec![FeatureVariation {
                tag: Tag::new(tag),
                conditions: vec![Condition { axis: wght, min: generated_from, max: 1.0 }],
                substitutions: vec![(GlyphId16::new(1), GlyphId16::new(2))],
            }],
            axes: vec![wght],
            ..GeneratedLookups::default()
        };
        let feature = std::str::from_utf8(tag).unwrap();
        let code = format!("{SYSTEMS}conditionset heavy {{ wght {block_from} 900; }} heavy;\nvariation {feature} heavy {{ sub c by d; }} {feature};");
        let made = gsub(&code, true, Some(&generated));
        for at in [450.0, 540.0, 600.0, 700.0] {
            let mut want = std::collections::BTreeSet::new();
            if (at - 400.0) / 500.0 >= generated_from {
                want.insert((0, 1, 2));
            }
            if at >= block_from {
                want.insert((0, 3, 4));
            }
            assert_eq!(rules(&made, b"latn", b"dflt", normalized(at)), want, "{feature} {generated_from} {block_from} at {at}");
        }
    }
}

#[test]
fn names_reach_a_feature_whose_rules_are_all_in_variation_blocks() {
    for (tag, names) in [("ss01", "featureNames { name \"Alt\"; };"), ("cv01", "cvParameters { FeatUILabelNameID { name \"Alt\"; }; };")] {
        let code = format!(
            "{SYSTEMS}conditionset heavy {{ wght 650 900; }} heavy;\nfeature {tag} {{ {names} }} {tag};\n\
             variation {tag} heavy {{ script latn; sub a by b; }} {tag};"
        );
        let b = gsub(&code, true, None);
        let features = records(&b, u16_at(&b, 6), u16_at(&b, 6));
        let named: Vec<usize> = features.iter().filter(|r| r.0 == tag.as_bytes()).map(|r| u16_at(&b, r.1)).collect();
        assert!(!named.is_empty() && named.iter().all(|params| *params != 0), "{tag}: {named:?}");
        assert!(features.iter().all(|r| r.0 == tag.as_bytes()), "a stand-in tag is left: {features:?}");
        let want = std::collections::BTreeSet::from([(0, 1, 2)]);
        assert_eq!(rules(&b, b"latn", b"dflt", normalized(700.0)), want, "{tag}");
        assert!(rules(&b, b"latn", b"dflt", normalized(500.0)).is_empty(), "{tag}");
    }
}

// ── Conditions of different blocks together ─────────────────────────────────────────────────

/// The variable font of `code` as the assembly compiles it, with the conditions of all its blocks.
fn overlaid(code: &str, generated: Option<&glyphcraft_fea::GeneratedLookups>) -> Result<glyphcraft_fea::Compiled, Vec<String>> {
    let (directives, _) = crate::lower::lower(code, true).unwrap();
    let mut syntax = VariableSyntax::new(weight(), LowerTarget::Variable);
    let text = syntax.lower(&directives).unwrap().text;
    let conditions = syntax.conditions();
    let files = VirtualFiles::new("features.fea", &text).unwrap();
    let order = GlyphOrder::new(GLYPHS.iter().map(|g| g.to_string()).collect()).unwrap();
    let axes = Wght::new();
    let mut request = CompileRequest::new(&files, &order);
    request.variations = Some(&axes);
    request.overlaid = &conditions;
    request.generated = generated;
    glyphcraft_fea::compile(&request).map_err(|d| d.into_iter().map(|d| d.message).collect())
}

/// Weights in and outside the overlaps of the conditions below, none on a limit.
const SAMPLES: [f64; 6] = [450.0, 550.0, 650.0, 750.0, 850.0, 890.0];

#[test]
fn features_whose_conditions_overlap_apply_together_as_in_the_static_font() {
    let codes = [
        // One inside the other, a partial overlap, and disjoint ones.
        "feature ccmp { condition 500 < wght; sub a by b; } ccmp; feature liga { condition 600 < wght; sub c by d; } liga;",
        "feature ccmp { condition 500 < wght < 700; sub a by b; } ccmp; feature liga { condition 600 < wght < 800; sub c by d; } liga;",
        "feature ccmp { condition wght < 500; sub a by b; } ccmp; feature liga { condition 600 < wght; sub c by d; } liga;",
        // Three, with rules outside the conditions.
        "feature ccmp { sub e by f; condition 500 < wght; sub a by b; } ccmp; feature liga { condition 600 < wght < 800; sub c by d; } liga; \
         feature calt { condition 700 < wght; sub b by c; } calt;",
        // Two blocks of one tag.
        "feature ccmp { condition 500 < wght < 800; sub a by b; } ccmp; feature ccmp { condition 600 < wght; sub c by d; } ccmp;",
    ];
    let axes = weight();
    for body in codes {
        let code = format!("{SYSTEMS}{body}");
        let varied = overlaid(&code, None).unwrap_or_else(|e| panic!("{code}\n{e:?}")).gsub.unwrap_or_default();
        for wght in SAMPLES {
            let plain = gsub(&at(&code, &axes, &[wght]), false, None);
            for script in [b"DFLT", b"latn"] {
                assert_eq!(rules(&varied, script, b"dflt", normalized(wght)), rules(&plain, script, b"dflt", 0), "{body} at {wght}");
            }
        }
    }
}

#[test]
fn positioning_features_whose_conditions_overlap_apply_together() {
    let bodies = [
        "feature kern { condition 500 < wght < 700; pos a 10; } kern; feature cpsp { condition 600 < wght < 800; pos b 20; } cpsp;",
        // One condition inside another of the same feature: the rules of the outer one apply once.
        "feature kern { condition 500 < wght; pos a 10; condition 600 < wght < 800; pos b 20; } kern;",
        "feature kern { condition 500 < wght; pos a 10; condition 600 < wght < 800; pos b 20; } kern; \
         feature cpsp { condition 700 < wght; pos a 40; } cpsp;",
    ];
    let axes = weight();
    for body in bodies {
        let code = format!("{SYSTEMS}{body}");
        let varied = overlaid(&code, None).unwrap_or_else(|e| panic!("{code}\n{e:?}")).gpos.unwrap_or_default();
        for wght in SAMPLES {
            let files = VirtualFiles::new("features.fea", &at(&code, &axes, &[wght])).unwrap();
            let order = GlyphOrder::new(GLYPHS.iter().map(|g| g.to_string()).collect()).unwrap();
            let plain = glyphcraft_fea::compile(&CompileRequest::new(&files, &order)).unwrap().gpos.unwrap_or_default();
            assert_eq!(advances(&varied, b"latn", b"dflt", normalized(wght)), advances(&plain, b"latn", b"dflt", 0), "{body} at {wght}");
        }
    }
}

/// The rules of each lookup a shaper applies at `at` to Latin text, in the order it applies them.
fn applied(b: &[u8], at: i16) -> Vec<Vec<(usize, usize, usize)>> {
    let numbers: std::collections::BTreeSet<usize> = lookup_numbers_at(b, b"latn", b"dflt", at).into_iter().collect();
    let lookup = |index: usize| u16_at(b, 8) + u16_at(b, u16_at(b, 8) + 2 + 2 * index);
    numbers.into_iter().map(|index| single_substitutions(b, vec![lookup(index)]).into_iter().collect()).collect()
}

/// Compares the lookups of the variable font of `body` at each sample weight with the static font's.
fn assert_same_lookups(body: &str) {
    let code = format!("{SYSTEMS}{body}");
    let varied = overlaid(&code, None).unwrap_or_else(|e| panic!("{code}\n{e:?}")).gsub.unwrap_or_default();
    for wght in SAMPLES {
        let plain = gsub(&at(&code, &weight(), &[wght]), false, None);
        assert_eq!(applied(&varied, normalized(wght)), applied(&plain, 0), "{body} at {wght}");
    }
}

/// `{1}`, `{2}` and `{3}` are conditions. Each stretch starts with a lookup of its own, as the rules
/// of two stretches share a lookup in the static font alone.
#[test]
fn a_named_lookup_applies_in_its_place_in_every_region() {
    let regions = [
        // One in the other, either way round.
        ("500 < wght", "600 < wght < 800"),
        ("600 < wght < 800", "500 < wght"),
        // A partial overlap, either way round.
        ("500 < wght < 700", "600 < wght < 800"),
        ("600 < wght < 800", "500 < wght < 700"),
        // Equal, and without a common weight.
        ("600 < wght", "600 < wght"),
        ("wght < 500", "600 < wght"),
    ];
    let bodies = [
        // Rules on both sides of a block, which could share a lookup, and which feed each other.
        "{1} sub a by b; lookup n { sub e by f; } n; sub b by c; {2} lookup m { sub c by d; } m; sub d by e;",
        // A block behind a rule only, and two blocks in a row.
        "{1} sub a by b; lookup n { sub b by c; } n; {2} lookup m { sub c by d; } m; lookup o { sub d by e; } o;",
        // Blocks alone.
        "{1} lookup n { sub b by c; } n; {2} lookup m { sub c by d; } m;",
        // A block without rules.
        "{1} sub a by b; lookup x { } x; sub b by c; {2} lookup m { sub c by d; } m; lookup y { # sub a by b;\n } y; sub d by e;",
        // Flags set in a block hold behind it.
        "{1} lookup n { lookupflag IgnoreMarks; sub a by b; } n; sub b by c; lookupflag 0; {2} lookup m { sub c by d; } m; sub d by e;",
        // Blocks named again in their own stretch.
        "{1} sub a by b; lookup n { sub b by c; } n; lookup n; {2} lookup m { sub c by d; } m; sub d by e; lookup m;",
        // Rules outside the conditions, with a lookup that both stretches name.
        "lookup o { sub f by e; } o; {1} lookup o; sub a by b; lookup n { sub b by c; } n; {2} lookup m { sub c by d; } m; lookup o;",
    ];
    for body in bodies {
        for (one, two) in regions {
            let body = body.replace("{1}", &format!("condition {one};")).replace("{2}", &format!("condition {two};"));
            assert_same_lookups(&format!("feature ccmp {{ {body} }} ccmp;"));
        }
    }
}

/// The third condition makes a region ahead of the one in which the second stretch names the lookup of
/// the first, so the lookup has a new name there.
#[test]
fn a_reference_behind_a_lookup_written_again_names_the_new_one() {
    let body = "condition 500 < wght; sub a by b; lookup n { sub b by c; } n; condition 600 < wght; lookup n; lookup m { sub c by d; } m; \
                condition 700 < wght < 800; lookup o { sub d by e; } o;";
    let code = format!("feature ccmp {{ {body} }} ccmp;");
    assert_same_lookups(&code);
    let text = variable(&code, &weight()).unwrap();
    assert_eq!(text.matches("lookup n {").count(), 1, "{text}");
    assert_eq!(text.matches("lookup n;").count(), 1, "the first region alone has the lookup itself: {text}");
    // The names keep clear of the code's own.
    let taken = code.replace("lookup o {", "lookup n_gcRegion0 {").replace("} o;", "} n_gcRegion0;");
    assert_same_lookups(&taken);
}

#[test]
fn a_copied_lookup_keeps_its_contextual_references_and_leaves_out_mark_classes() {
    let code = "feature ccmp { condition 500 < wght; sub a by b; lookup n { sub b by c; } n; sub b' lookup n c; \
                lookup m useExtension { sub c by d; } m; condition 600 < wght; sub d by e; } ccmp;";
    let text = variable(code, &weight()).unwrap();
    assert!(text.contains("sub b' lookup n c;"), "{text}");
    assert!(text.contains("lookup n_gcRegion0 { sub b by c; } n_gcRegion0; sub b' lookup n_gcRegion0 c;"), "{text}");
    assert!(text.contains("lookup m_gcRegion1 useExtension { sub c by d; } m_gcRegion1;"), "{text}");
    let marks = "feature mark { condition 500 < wght; pos base c <anchor 1 1> mark @LOW; \
                 lookup m { markClass f <anchor 0 0> @TOP; pos base a <anchor 0 0> mark @TOP; } m; condition 600 < wght; pos a 10; } mark;";
    let text = variable(marks, &weight()).unwrap();
    assert_eq!(text.matches("mark @TOP;").count(), 2, "{text}");
    assert_eq!(text.matches("markClass").count(), 1, "{text}");
}

/// The copies leave the mark classes out, so the length of the text does not limit the work.
#[test]
fn text_read_again_for_many_regions_is_capped() {
    let marks = "markClass f <anchor 0 0> @TOP; ".repeat(12_000);
    let nested: String = (0..60).map(|i| format!("condition {} < wght; sub a by b; ", 502 + i)).collect();
    let error = refused(&format!("feature mark {{ condition 501 < wght; sub b by c; {marks} {nested} }} mark;"), &weight());
    assert!(error.message.contains("larger than"), "{}", error.message);
}

#[test]
fn another_feature_cannot_apply_a_lookup_with_several_names() {
    let rules = "condition 500 < wght; sub a by b; lookup n { sub b by c; } n; condition 600 < wght; sub c by d;";
    for other in ["condition 500 < wght; lookup n;", "lookup n;"] {
        let code = format!("feature ccmp {{ {rules} }} ccmp; feature liga {{ {other} }} liga;");
        let error = refused(&code, &weight());
        assert!(error.message.contains("lookup `n`") && error.message.contains("feature `ccmp`"), "{}", error.message);
        assert_eq!(code.get(error.offset..error.offset + error.len), Some("n"), "{other}");
        // In a rule, and in the next text of the assembly.
        let mut syntax = VariableSyntax::new(weight(), LowerTarget::Variable);
        syntax.lower(&format!("feature ccmp {{ {rules} }} ccmp;")).unwrap();
        syntax.lower("feature calt { sub b' lookup n c; } calt;").unwrap();
        assert!(syntax.lower(&format!("feature liga {{ {other} }} liga;")).is_err(), "{other}");
    }
    // Flags that no rule behind the block has need no copy. Inside a feature the flags of a block go on into the next one.
    let flags = "feature ccmp { condition 500 < wght; lookup n { lookupflag IgnoreMarks; sub b by c; } n; condition 600 < wght; \
                 lookup m { lookupflag 0; sub c by d; } m; } ccmp;";
    assert_same_lookups(flags);
    variable(&format!("{flags} feature liga {{ condition 500 < wght; lookup n; }} liga;"), &weight()).unwrap();
    // One lookup that every region refers to has one name.
    let single =
        "feature ccmp { condition 500 < wght; lookup n { sub b by c; } n; condition 600 < wght; sub c by d; } ccmp; feature liga { lookup n; } liga;";
    variable(single, &weight()).unwrap();
}

/// The upper limit is inclusive in a variable font, so both conditions hold there.
#[test]
fn conditions_that_share_a_limit_both_apply_at_it() {
    let code = format!(
        "{SYSTEMS}feature ccmp {{ condition 500 < wght < 600; sub a by b; }} ccmp; feature liga {{ condition 600 < wght; sub c by d; }} liga;"
    );
    let varied = overlaid(&code, None).unwrap().gsub.unwrap_or_default();
    assert_eq!(rules(&varied, b"latn", b"dflt", normalized(600.0)), std::collections::BTreeSet::from([(0, 1, 2), (0, 3, 4)]));
}

#[test]
fn a_variation_block_of_the_same_feature_applies_beside_a_condition() {
    let code = format!(
        "{SYSTEMS}feature ccmp {{ condition 500 < wght; sub a by b; }} ccmp;\n\
         conditionset heavy {{ wght 600 900; }} heavy;\nvariation ccmp heavy {{ sub c by d; }} ccmp;"
    );
    let varied = overlaid(&code, None).unwrap().gsub.unwrap_or_default();
    for (wght, want) in [(450.0, vec![]), (550.0, vec![(0, 1, 2)]), (650.0, vec![(0, 1, 2), (0, 3, 4)])] {
        assert_eq!(rules(&varied, b"latn", b"dflt", normalized(wght)).into_iter().collect::<Vec<_>>(), want, "at {wght}");
    }
}

/// The record of a condition both blocks have does not say which of its rules the inner condition has again.
#[test]
fn two_blocks_of_a_feature_with_a_condition_inside_a_shared_one_are_refused() {
    let code = format!(
        "{SYSTEMS}feature ccmp {{ condition 500 < wght; sub a by b; condition 600 < wght < 700; sub c by d; }} ccmp; \
         feature ccmp {{ condition 500 < wght; sub e by f; }} ccmp;"
    );
    let errors = overlaid(&code, None).err().unwrap_or_default();
    assert!(errors.iter().any(|e| e.contains("several blocks of the feature `ccmp`")), "{errors:?}");
}

#[test]
fn generated_substitutions_apply_beside_features_whose_conditions_overlap() {
    use glyphcraft_fea::{Condition, FeatureVariation, GeneratedLookups, GlyphId16};
    let wght = Tag::new(b"wght");
    let generated = GeneratedLookups {
        feature_variations: vec![FeatureVariation {
            tag: Tag::new(b"rvrn"),
            conditions: vec![Condition { axis: wght, min: 0.5, max: 1.0 }],
            substitutions: vec![(GlyphId16::new(5), GlyphId16::new(6))],
        }],
        axes: vec![wght],
        ..GeneratedLookups::default()
    };
    let code = format!(
        "{SYSTEMS}feature ccmp {{ condition 500 < wght; sub a by b; }} ccmp; feature liga {{ condition 600 < wght < 800; sub c by d; }} liga;"
    );
    let varied = overlaid(&code, Some(&generated)).unwrap().gsub.unwrap_or_default();
    for at in SAMPLES {
        let mut want = std::collections::BTreeSet::new();
        if at > 500.0 {
            want.insert((0, 1, 2));
        }
        if at > 600.0 && at < 800.0 {
            want.insert((0, 3, 4));
        }
        if at >= 650.0 {
            want.insert((0, 5, 6));
        }
        assert_eq!(rules(&varied, b"latn", b"dflt", normalized(at)), want, "at {at}");
    }
}

#[test]
fn a_script_only_a_condition_names_has_the_default_rules_outside_it() {
    let bodies = [
        "condition 600 < wght; script grek; sub a by b;",
        "sub c by d; condition 600 < wght; script grek; sub a by b;",
        "sub c by d; condition 600 < wght; script grek; language TRK; sub a by b;",
        // The default script has rules under a condition only.
        "condition 500 < wght; sub a by b; condition 600 < wght; script grek; sub c by d;",
    ];
    let axes = weight();
    for body in bodies {
        let code = format!("{SYSTEMS}feature ccmp {{ {body} }} ccmp;");
        let varied = overlaid(&code, None).unwrap_or_else(|e| panic!("{code}\n{e:?}")).gsub.unwrap_or_default();
        for wght in SAMPLES {
            let plain = gsub(&at(&code, &axes, &[wght]), false, None);
            for (script, language) in [(b"DFLT", b"dflt"), (b"latn", b"dflt"), (b"grek", b"dflt"), (b"grek", b"TRK ")] {
                assert_eq!(
                    rules(&varied, script, language, normalized(wght)),
                    rules(&plain, script, language, 0),
                    "{body} at {wght}: {script:?} {language:?}"
                );
            }
        }
    }
}

/// Generated substitutions are for every script, and don't stand for rules of the code.
#[test]
fn a_script_only_a_condition_names_has_the_default_rules_where_only_generated_substitutions_apply() {
    use glyphcraft_fea::{Condition, FeatureVariation, GeneratedLookups, GlyphId16};
    let wght = Tag::new(b"wght");
    let generated = GeneratedLookups {
        feature_variations: vec![FeatureVariation {
            tag: Tag::new(b"rvrn"),
            conditions: vec![Condition { axis: wght, min: 0.55, max: 1.0 }],
            substitutions: vec![(GlyphId16::new(5), GlyphId16::new(6))],
        }],
        axes: vec![wght],
        ..GeneratedLookups::default()
    };
    let code = format!("{SYSTEMS}feature ccmp {{ sub c by d; condition 600 < wght < 800; script grek; sub a by b; }} ccmp;");
    let varied = overlaid(&code, Some(&generated)).unwrap().gsub.unwrap_or_default();
    let wanted = [(450.0, vec![(0, 3, 4)]), (650.0, vec![(0, 1, 2)]), (750.0, vec![(0, 1, 2), (0, 5, 6)]), (850.0, vec![(0, 3, 4), (0, 5, 6)])];
    for (at, want) in wanted {
        assert_eq!(rules(&varied, b"grek", b"dflt", normalized(at)).into_iter().collect::<Vec<_>>(), want, "at {at}");
    }
}

/// Each language system with the rules of the static font at every weight, for code whose conditions
/// name languages.
#[test]
fn a_language_only_a_condition_names_has_the_default_languages_rules_outside_it() {
    let liga = "feature liga { sub e by f; } liga;";
    let codes = [
        // With default rules in the feature and without.
        format!("feature ccmp {{ sub c by d; condition 600 < wght; script latn; language TRK; sub a by b; }} ccmp; {liga}"),
        format!("feature ccmp {{ condition 600 < wght; script latn; language TRK; sub a by b; }} ccmp; {liga}"),
        // Before any script statement.
        format!("feature ccmp {{ sub c by d; condition 600 < wght; language TRK; sub a by b; }} ccmp; {liga}"),
        // Several languages in one statement.
        format!("feature ccmp {{ sub c by d; condition 600 < wght; script latn; language AZE TRK; sub a by b; }} ccmp; {liga}"),
        // Another feature has the language everywhere.
        "feature ccmp { sub c by d; condition 600 < wght; script latn; language TRK; sub a by b; } ccmp; \
         feature liga { sub e by f; script latn; language TRK; sub d by e; } liga;"
            .to_string(),
        // The feature names it outside the condition, where it has no rules for it.
        format!("feature ccmp {{ script latn; language TRK; condition 600 < wght; sub a by b; }} ccmp; {liga}"),
        // A second condition, around the one that names the language and past its end.
        format!(
            "feature ccmp {{ sub c by d; condition 500 < wght; sub b by a; \
             condition 600 < wght < 800; script latn; language TRK; sub a by b; }} ccmp; {liga}"
        ),
        // Conditions of two features name it.
        "feature ccmp { sub c by d; condition 500 < wght < 700; script latn; language TRK; sub a by b; } ccmp; \
         feature liga { sub e by f; condition 600 < wght < 800; script latn; language TRK; sub b by c; } liga;"
            .to_string(),
        // The language is declared, and so has the first rules of each feature everywhere.
        format!("languagesystem latn TRK;\nfeature ccmp {{ sub c by d; condition 600 < wght; script latn; language TRK; sub a by b; }} ccmp; {liga}"),
    ];
    let axes = weight();
    for body in codes {
        let code = format!("{SYSTEMS}{body}");
        let varied = overlaid(&code, None).unwrap_or_else(|e| panic!("{code}\n{e:?}")).gsub.unwrap_or_default();
        for wght in SAMPLES {
            let plain = gsub(&at(&code, &axes, &[wght]), false, None);
            for script in [b"DFLT", b"latn"] {
                for language in [b"dflt", b"AZE ", b"TRK "] {
                    assert_eq!(
                        rules(&varied, script, language, normalized(wght)),
                        rules(&plain, script, language, 0),
                        "{body} at {wght}: {script:?} {language:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_language_only_a_condition_names_has_the_default_languages_positioning_outside_it() {
    let code = format!(
        "{SYSTEMS}feature kern {{ pos a 10; condition 600 < wght < 800; script latn; language TRK; pos b 20; }} kern; \
         feature cpsp {{ pos c 40; }} cpsp;"
    );
    let varied = overlaid(&code, None).unwrap().gpos.unwrap_or_default();
    for wght in SAMPLES {
        let files = VirtualFiles::new("features.fea", &at(&code, &weight(), &[wght])).unwrap();
        let order = GlyphOrder::new(GLYPHS.iter().map(|g| g.to_string()).collect()).unwrap();
        let plain = glyphcraft_fea::compile(&CompileRequest::new(&files, &order)).unwrap().gpos.unwrap_or_default();
        for language in [b"dflt", b"TRK "] {
            assert_eq!(advances(&varied, b"latn", language, normalized(wght)), advances(&plain, b"latn", language, 0), "{wght}: {language:?}");
        }
    }
}

/// Generated substitutions are for every language, and don't stand for rules of the code.
#[test]
fn a_language_only_a_condition_names_keeps_the_generated_substitutions() {
    use glyphcraft_fea::{Condition, FeatureVariation, GeneratedLookups, GlyphId16};
    let wght = Tag::new(b"wght");
    let generated = GeneratedLookups {
        feature_variations: vec![FeatureVariation {
            tag: Tag::new(b"rvrn"),
            conditions: vec![Condition { axis: wght, min: 0.55, max: 1.0 }],
            substitutions: vec![(GlyphId16::new(2), GlyphId16::new(3))],
        }],
        axes: vec![wght],
        ..GeneratedLookups::default()
    };
    let code = format!(
        "{SYSTEMS}feature ccmp {{ sub c by d; condition 600 < wght < 800; script latn; language TRK; sub a by b; }} ccmp; \
         feature liga {{ sub e by f; }} liga;"
    );
    let varied = overlaid(&code, Some(&generated)).unwrap().gsub.unwrap_or_default();
    let wanted = [
        (450.0, vec![(0, 3, 4), (0, 5, 6)]),
        (650.0, vec![(0, 1, 2), (0, 3, 4)]),
        (750.0, vec![(0, 1, 2), (0, 2, 3), (0, 3, 4)]),
        (850.0, vec![(0, 2, 3), (0, 3, 4), (0, 5, 6)]),
    ];
    for (at, want) in wanted {
        assert_eq!(rules(&varied, b"latn", b"TRK ", normalized(at)).into_iter().collect::<Vec<_>>(), want, "at {at}");
    }
}

/// Other code of the feature that names the language, or may, has its rules for it kept.
#[test]
fn a_language_that_other_code_of_the_feature_names_keeps_its_rules_outside_the_condition() {
    let block = "feature ccmp { sub c by d; condition 600 < wght < 800; script latn; language TRK; sub a by b; } ccmp;";
    let languages = |code: &str| {
        let mut syntax = VariableSyntax::new(weight(), LowerTarget::Variable);
        syntax.lower(code).unwrap();
        syntax.conditions().into_iter().flat_map(|block| block.languages).collect::<Vec<_>>()
    };
    let trk = glyphcraft_fea::ConditionLanguage { script: Some(Tag::new(b"latn")), language: Tag::new(b"TRK "), regions: vec![0] };
    assert_eq!(languages(block), std::slice::from_ref(&trk));
    assert_eq!(languages(&format!("{block} feature liga {{ script latn; language TRK; sub e by f; }} liga;")), std::slice::from_ref(&trk));
    assert_eq!(languages(&format!("{block} feature ccmp {{ script grek; language TRK; sub e by f; }} ccmp;")), [trk]);
    let others = [
        "feature ccmp { script latn; language AZE TRK; sub e by f; } ccmp;",
        "feature ccmp { language TRK; sub e by f; } ccmp;",
        "feature ccmp { condition 700 < wght; sub b by c; condition; script latn; language TRK; sub e by f; } ccmp;",
        "feature ccmp { include(more.fea); } ccmp;",
        "include(more.fea);",
        "conditionset heavy { wght 700 900; } heavy; variation ccmp heavy { script latn; language TRK; sub e by f; } ccmp;",
    ];
    for other in others {
        assert!(languages(&format!("{block}\n{other}")).is_empty(), "{other}");
        assert!(languages(&format!("{other}\n{block}")).is_empty(), "{other}");
    }
    let varied = overlaid(&format!("{SYSTEMS}{block}\nfeature ccmp {{ script latn; language TRK; sub e by f; }} ccmp;"), None).unwrap();
    let varied = varied.gsub.unwrap_or_default();
    for wght in SAMPLES {
        assert!(rules(&varied, b"latn", b"TRK ", normalized(wght)).contains(&(0, 5, 6)), "at {wght}");
    }
}

/// A hundred intervals that each overlap all the others cut the axis into 5,050.
#[test]
fn too_many_overlaps_are_refused_with_the_features() {
    let mut code = SYSTEMS.to_string();
    for i in 0..100 {
        code.push_str(&format!("feature f{i:03} {{ condition {} < wght < {}; sub a by b; }} f{i:03};\n", 400 + i, 650 + i));
    }
    let errors = overlaid(&code, None).err().unwrap_or_default();
    assert!(errors.iter().any(|e| e.contains("`f000`") && e.contains("more than 4096 regions")), "{errors:?}");
}
