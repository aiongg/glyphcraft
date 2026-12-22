//! VOLT to feature code: expected texts are fontTools `voltLib.voltToFea` output for the same
//! projects (its test suite, MIT), so a difference is a difference from the oracle.

use super::*;

fn fea(volt: &str) -> String {
    volt_to_fea(volt).unwrap_or_else(|e| panic!("{e}")).0
}

#[test]
fn volt_glyph_definitions_become_gdef_classes() {
    assert_eq!(
        fea("DEF_GLYPH \"f_f\" ID 320 TYPE LIGATURE COMPONENTS 2 END_GLYPH"),
        "@GDEF_ligature = [f_f];\ntable GDEF {\n    GlyphClassDef , @GDEF_ligature, , ;\n} GDEF;\n"
    );
    assert_eq!(fea("DEF_GLYPH \"glyph20\" ID 20 END_GLYPH"), "");
    // A glyph named like a keyword is escaped.
    assert_eq!(
        fea("DEF_GLYPH \"by\" ID 1 TYPE MARK END_GLYPH"),
        "@GDEF_mark = [\\by];\ntable GDEF {\n    GlyphClassDef , , @GDEF_mark, ;\n} GDEF;\n"
    );
}

#[test]
fn volt_groups_are_sorted_before_the_groups_that_name_them() {
    let text = fea("DEF_GROUP \"TestGroup\"\nENUM GROUP \"Group1\" GROUP \"Group2\" END_ENUM\nEND_GROUP\n\
         DEF_GROUP \"Group1\"\nENUM GLYPH \"a\" GLYPH \"b\" GLYPH \"c\" GLYPH \"d\" END_ENUM\nEND_GROUP\n\
         DEF_GROUP \"Group2\"\nENUM GLYPH \"e\" GLYPH \"f\" GLYPH \"g\" GLYPH \"h\" END_ENUM\nEND_GROUP\n");
    assert_eq!(text, "# Glyph classes\n@Group1 = [a b c d];\n@Group2 = [e f g h];\n@TestGroup = [@Group1 @Group2];");
    assert_eq!(
        fea("DEF_GROUP \"foo\" ENUM GLYPH \"foo\" ENUM GLYPH \"foo.1\" GLYPH \"foo.2\" END_ENUM END_ENUM END_GROUP"),
        "# Glyph classes\n@foo = [foo foo.1 foo.2];"
    );
}

#[test]
fn volt_feature_with_sub_lookups_and_flags() {
    let text = fea(concat!(
        "DEF_SCRIPT NAME \"Latin\" TAG \"latn\"\nDEF_LANGSYS NAME \"Romanian\" TAG \"ROM \"\n",
        "DEF_FEATURE NAME \"Fractions\" TAG \"frac\"\nLOOKUP \"fraclookup\\1\"\nLOOKUP \"fraclookup\\1\"\n",
        "END_FEATURE\nEND_LANGSYS\nEND_SCRIPT\n",
        "DEF_LOOKUP \"fraclookup\\1\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION RTL\nIN_CONTEXT\nEND_CONTEXT\n",
        "AS_SUBSTITUTION\nSUB GLYPH \"one\" GLYPH \"slash\" GLYPH \"two\"\nWITH GLYPH \"one_slash_two.frac\"\nEND_SUB\nEND_SUBSTITUTION\n",
        "DEF_LOOKUP \"fraclookup\\2\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION RTL\nIN_CONTEXT\nEND_CONTEXT\n",
        "AS_SUBSTITUTION\nSUB GLYPH \"one\" GLYPH \"slash\" GLYPH \"three\"\nWITH GLYPH \"one_slash_three.frac\"\nEND_SUB\nEND_SUBSTITUTION",
    ));
    assert_eq!(
        text,
        concat!(
            "\n# Lookups\nlookup fraclookup {\n    lookupflag RightToLeft;\n    # fraclookup\\1\n",
            "    sub one slash two by one_slash_two.frac;\n    subtable;\n    # fraclookup\\2\n",
            "    sub one slash three by one_slash_three.frac;\n} fraclookup;\n\n",
            "# Features\nfeature frac {\n    script latn;\n    language ROM exclude_dflt;\n    lookup fraclookup;\n} frac;\n",
        )
    );
}

#[test]
fn volt_contexts_call_a_chained_lookup() {
    let text = fea(concat!(
        "DEF_GROUP \"Hebrew\" ENUM GLYPH \"uni05D0\" GLYPH \"uni05D1\" END_ENUM END_GROUP\n",
        "DEF_LOOKUP \"HebrewCurrency\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\n",
        "EXCEPT_CONTEXT\nRIGHT GROUP \"Hebrew\"\nRIGHT GLYPH \"one.Hebr\"\nEND_CONTEXT\n",
        "IN_CONTEXT\nLEFT GROUP \"Hebrew\"\nLEFT GLYPH \"one.Hebr\"\nEND_CONTEXT\n",
        "AS_SUBSTITUTION\nSUB GLYPH \"dollar\"\nWITH GLYPH \"dollar.Hebr\"\nEND_SUB\nEND_SUBSTITUTION",
    ));
    assert_eq!(
        text,
        concat!(
            "# Glyph classes\n@Hebrew = [uni05D0 uni05D1];\n\n# Lookups\n",
            "lookup HebrewCurrency_chained {\n    sub dollar by dollar.Hebr;\n} HebrewCurrency_chained;\n\n",
            "lookup HebrewCurrency {\n    ignore sub dollar' @Hebrew one.Hebr;\n",
            "    sub @Hebrew one.Hebr dollar' lookup HebrewCurrency_chained;\n} HebrewCurrency;\n",
        )
    );
}

#[test]
fn volt_alternates_and_empty_substitutions() {
    let (text, warnings) = volt_to_fea(concat!(
        "DEF_GROUP \"b\" ENUM GLYPH \"b\" END_ENUM END_GROUP\n",
        "DEF_LOOKUP \"test\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\nIN_CONTEXT\nEND_CONTEXT\nAS_SUBSTITUTION\n",
        "SUB GLYPH \"a\"\nWITH GLYPH \"a.alt1\"\nEND_SUB\nSUB GLYPH \"a\"\nWITH GLYPH \"a.alt2\"\nEND_SUB\n",
        "SUB GROUP \"b\"\nWITH GROUP \"b\"\nEND_SUB\nSUB GLYPH \"b\"\nWITH GLYPH \"b.alt\"\nEND_SUB\nSUB WITH\nEND_SUB\nEND_SUBSTITUTION",
    ))
    .unwrap();
    assert_eq!(text, "# Glyph classes\n@b = [b];\n\n# Lookups\nlookup test {\n    sub a from [a.alt1 a.alt2];\n    sub b from [b b.alt];\n} test;\n");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings.iter().all(|w| w.contains("Ignoring empty substitution")));
}

#[test]
fn volt_mark_attachment_on_a_ligature_and_anchor_devices() {
    let text = fea(concat!(
        "DEF_LOOKUP \"TestLookup\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\nIN_CONTEXT\nEND_CONTEXT\n",
        "AS_POSITION\nATTACH GLYPH \"f_f\"\nTO GLYPH \"acutecomb\" AT ANCHOR \"top\"\nEND_ATTACH\nEND_POSITION\n",
        "DEF_GLYPH \"f_f\" ID 120 TYPE LIGATURE COMPONENTS 2 END_GLYPH\n",
        "DEF_ANCHOR \"top\" ON 120 GLYPH f_f COMPONENT 1 AT POS DX 250 DY 450 END_POS END_ANCHOR\n",
        "DEF_ANCHOR \"MARK_top\" ON 120 GLYPH acutecomb COMPONENT 1 AT POS  END_POS END_ANCHOR",
    ));
    assert_eq!(
        text,
        concat!(
            "\n# Mark classes\nmarkClass acutecomb <anchor 0 0> @top.TestLookup;\n\n# Lookups\n",
            "lookup TestLookup {\n    pos ligature f_f\n            <anchor 250 450> mark @top.TestLookup\n",
            "        ligComponent\n            <anchor NULL>;\n} TestLookup;\n\n",
            "@GDEF_ligature = [f_f];\ntable GDEF {\n    GlyphClassDef , @GDEF_ligature, , ;\n} GDEF;\n",
        )
    );
    let text = fea(concat!(
        "DEF_ANCHOR \"MARK_top\" ON 123 GLYPH diacglyph COMPONENT 1 AT POS DX 0 DY 456 ADJUST_BY 12 AT 34 ",
        "ADJUST_BY 56 AT 78 END_POS END_ANCHOR\n",
        "DEF_ANCHOR \"top\" ON 121 GLYPH baseglyph COMPONENT 1 AT POS DX 0 DY 0END_POS END_ANCHOR\n",
        "DEF_LOOKUP \"test\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\nAS_POSITION\n",
        "ATTACH GLYPH \"baseglyph\"\nTO GLYPH \"diacglyph\" AT ANCHOR \"top\"\nEND_ATTACH\nEND_POSITION",
    ));
    assert_eq!(
        text,
        concat!(
            "\n# Mark classes\nmarkClass diacglyph <anchor 0 456 <device NULL> <device 34 12, 78 56>> @top.test;\n",
            "\n# Lookups\nlookup test {\n    pos base baseglyph\n        <anchor 0 0> mark @top.test;\n} test;\n",
        )
    );
}

#[test]
fn volt_pair_and_single_adjustments() {
    let text = fea(concat!(
        "DEF_LOOKUP \"kern1\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\nIN_CONTEXT\nEND_CONTEXT\n",
        "AS_POSITION\nADJUST_PAIR\n FIRST GLYPH \"A\"\n SECOND GLYPH \"V\"\n",
        " 1 1 BY POS ADV -30 END_POS POS END_POS\n",
        " 1 1 BY POS ADV -40 END_POS POS END_POS\n",
        "END_ADJUST\nEND_POSITION\n",
        "DEF_LOOKUP \"sup\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\nIN_CONTEXT\nEND_CONTEXT\n",
        "AS_POSITION\nADJUST_SINGLE GLYPH \"one\" BY POS DX 10 DY 200 END_POS\nEND_ADJUST\nEND_POSITION",
    ));
    assert_eq!(
        text,
        concat!("\n# Lookups\nlookup kern1 {\n    enum pos A V -40;\n} kern1;\n\n", "lookup sup {\n    pos one <10 200 0 0>;\n} sup;\n",)
    );
}

#[test]
fn volt_settings_and_tables_choice() {
    let (text, warnings) = volt_to_fea("CMAP_FORMAT 0 3 4").unwrap();
    assert_eq!(text, "");
    assert_eq!(warnings, vec!["Unsupported setting ignored: CMAP_FORMAT".to_string()]);
    let only_gsub = VoltOptions { tables: vec![*b"GSUB"], glyph_order: None };
    let (text, _) = convert("DEF_GLYPH \"a\" ID 1 TYPE BASE END_GLYPH", &only_gsub).unwrap();
    assert_eq!(text, "", "GDEF left out");
    let bad = VoltOptions { tables: vec![*b"kern"], glyph_order: None };
    assert!(convert("", &bad).is_err());
    // A font's glyph order renames the project's glyphs by id.
    let order = VoltOptions { tables: Vec::new(), glyph_order: Some(vec![".notdef".into(), "A".into()]) };
    let (text, _) = convert("DEF_GLYPH \"glyph1\" ID 1 TYPE BASE END_GLYPH", &order).unwrap();
    assert!(text.starts_with("@GDEF_base = [A];"), "{text}");
    let short = VoltOptions { tables: Vec::new(), glyph_order: Some(vec![".notdef".into()]) };
    assert!(convert("DEF_GLYPH \"glyph1\" ID 1 END_GLYPH", &short).is_err(), "an id beyond the font");
}

#[test]
fn volt_bad_projects_fail_with_a_place_and_never_panic() {
    for (project, needle) in [
        ("DEF_GLYPH \"a\" ID -1 END_GLYPH", "Invalid glyph ID"),
        ("DEF_LOOKUP \"1x\" AS_SUBSTITUTION", "must start with a letter"),
        ("DEF_GROUP \"a\" END_GROUP DEF_GROUP \"A\" END_GROUP", "already defined"),
        ("DEF_GROUP \"a\" ENUM GROUP \"b\" END_ENUM END_GROUP DEF_GROUP \"b\" ENUM GROUP \"a\" END_ENUM END_GROUP", "cycle"),
        ("DEF_GROUP \"a\" ENUM GROUP \"missing\" END_ENUM END_GROUP", "used but undefined"),
        ("DEF_SCRIPT TAG \"latn\" DEF_LANGSYS TAG \"dflt\"", "END_LANGSYS"),
        ("DEF_GLYPH \"a", "terminate string"),
        ("$", "Unexpected character"),
        ("DEF_GLYPH \"a\" ID 99999999999999999999 END_GLYPH", "out of range"),
        (
            "DEF_LOOKUP \"k\" AS_POSITION ADJUST_PAIR FIRST GLYPH \"a\" SECOND GLYPH \"b\" 0 1 BY POS END_POS POS END_POS END_ADJUST END_POSITION",
            "ADJUST_PAIR",
        ),
        ("DEF_LOOKUP \"m\" AS_POSITION ATTACH GLYPH \"a\" TO GLYPH \"m\" AT ANCHOR \"top\" END_ATTACH END_POSITION", "no anchor"),
    ] {
        let e = volt_to_fea(project).expect_err(project).to_string();
        assert!(e.contains(needle), "{project}: {e}");
    }
    let deep = format!("DEF_GROUP \"g\" {} GLYPH \"a\" {} END_GROUP", "ENUM ".repeat(200), "END_ENUM ".repeat(200));
    assert!(volt_to_fea(&deep).is_err(), "nesting is bounded");
    // Groups that double at each level would expand beyond any budget.
    let mut project = String::from("DEF_GROUP \"g0\" ENUM GLYPH \"a\" GLYPH \"b\" END_ENUM END_GROUP\n");
    for i in 1..40 {
        project.push_str(&format!("DEF_GROUP \"g{i}\" ENUM GROUP \"g{}\" GROUP \"g{}\" END_ENUM END_GROUP\n", i - 1, i - 1));
    }
    project.push_str("DEF_ANCHOR \"MARK_top\" ON 2 GLYPH m COMPONENT 1 AT POS END_POS END_ANCHOR\n");
    project.push_str("DEF_LOOKUP \"m\" AS_POSITION ATTACH GROUP \"g39\" TO GLYPH \"m\" AT ANCHOR \"top\" END_ATTACH END_POSITION");
    let result = volt_to_fea(&project);
    assert!(matches!(result, Err(TablesError::TooLarge { .. })), "{:.300}", format!("{result:?}"));
    assert!(looks_like_volt("\u{feff}  DEF_GLYPH \"a\" ID 0 END_GLYPH"));
    assert!(!looks_like_volt("feature liga { } liga;"));
}

/// Cut-short projects and numbers beyond every range end with a result or a message, never a
/// panic.
#[test]
fn volt_cut_short_projects_and_huge_numbers_end_with_a_message() {
    let whole = concat!(
        "DEF_GLYPH \"f_f\" ID 1 TYPE LIGATURE COMPONENTS 2 END_GLYPH\n",
        "DEF_GLYPH \"acutecomb\" ID 2 TYPE MARK END_GLYPH\n",
        "DEF_SCRIPT NAME \"Latin\" TAG \"latn\"\nDEF_LANGSYS NAME \"Default\" TAG \"dflt\"\n",
        "DEF_FEATURE NAME \"Mark\" TAG \"mark\"\nLOOKUP \"TestLookup\"\nEND_FEATURE\nEND_LANGSYS\nEND_SCRIPT\n",
        "DEF_GROUP \"Märks\" ENUM GLYPH \"acutecomb\" END_ENUM END_GROUP\n",
        "DEF_LOOKUP \"TestLookup\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\nIN_CONTEXT\nEND_CONTEXT\n",
        "AS_POSITION\nATTACH GLYPH \"f_f\"\nTO GROUP \"Märks\" AT ANCHOR \"top\"\nEND_ATTACH\nEND_POSITION\n",
        "DEF_LOOKUP \"kern\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\nIN_CONTEXT\nEND_CONTEXT\n",
        "AS_POSITION\nADJUST_PAIR\n FIRST GLYPH \"A\"\n SECOND GLYPH \"V\"\n",
        " 1 1 BY POS ADV -30 ADJUST_BY 2 AT 12 END_POS POS END_POS\nEND_ADJUST\nEND_POSITION\n",
        "DEF_ANCHOR \"top\" ON 1 GLYPH f_f COMPONENT 1 AT POS DX 250 DY 450 END_POS END_ANCHOR\n",
        "DEF_ANCHOR \"MARK_top\" ON 2 GLYPH acutecomb COMPONENT 1 AT POS END_POS END_ANCHOR\n",
    );
    volt_to_fea(whole).unwrap_or_else(|e| panic!("{e}"));
    for (end, _) in whole.char_indices() {
        let _ = volt_to_fea(whole.get(..end).unwrap());
    }

    let attach = |components: &str, anchor_component: &str| {
        format!(
            "DEF_GLYPH \"f_f\" ID 1 TYPE LIGATURE COMPONENTS {components} END_GLYPH\n\
             DEF_ANCHOR \"top\" ON 1 GLYPH f_f COMPONENT {anchor_component} AT POS END_POS END_ANCHOR\n\
             DEF_ANCHOR \"MARK_top\" ON 2 GLYPH m COMPONENT 1 AT POS END_POS END_ANCHOR\n\
             DEF_LOOKUP \"l\" AS_POSITION ATTACH GLYPH \"f_f\" TO GLYPH \"m\" AT ANCHOR \"top\" END_ATTACH END_POSITION"
        )
    };
    let pair = |a: &str, b: &str| {
        format!(
            "DEF_LOOKUP \"k\" AS_POSITION ADJUST_PAIR FIRST GLYPH \"A\" SECOND GLYPH \"V\" {a} {b} BY POS END_POS POS END_POS END_ADJUST END_POSITION"
        )
    };
    for (project, needle) in [
        (attach("65536", "1"), "more than 65535 components"),
        (attach("9223372036854775807", "1"), "more than 65535 components"),
        (pair("9223372036854775807", "1"), "ADJUST_PAIR names coverage"),
        (pair("1", "-9223372036854775808"), "ADJUST_PAIR names coverage"),
        (pair("0", "1"), "ADJUST_PAIR names coverage"),
        ("DEF_GLYPH \"a\" ID -99999999999999999999 END_GLYPH".to_string(), "out of range"),
        ("DEF_LOOKUP \"c\" AS_POSITION ATTACH_CURSIVE EXIT GLYPH \"a\" ENTER GLYPH \"a\" END_ATTACH END_POSITION".to_string(), "no anchor"),
    ] {
        let e = volt_to_fea(&project).expect_err(&project).to_string();
        assert!(e.contains(needle), "{project}: {e}");
    }
    let short = VoltOptions { tables: Vec::new(), glyph_order: Some(vec![".notdef".into()]) };
    assert!(convert("DEF_GLYPH \"a\" ID 9223372036854775807 END_GLYPH", &short).is_err());
    for project in [
        attach("-3", "1"),
        attach("0", "1"),
        attach("2", "9223372036854775807"),
        attach("2", "-9223372036854775808"),
        "DEF_LOOKUP \"s\" AS_POSITION ADJUST_SINGLE GLYPH \"a\" BY POS ADV -9223372036854775808 ADJUST_BY 9223372036854775807 AT -9223372036854775808 END_POS END_ADJUST END_POSITION".to_string(),
        "DEF_ANCHOR \"MARK_top\" ON 9223372036854775807 GLYPH m COMPONENT -1 AT POS DX 9223372036854775807 END_POS END_ANCHOR".to_string(),
    ] {
        let _ = volt_to_fea(&project);
    }
    // A ligature at the largest component count converts, each component written.
    let (text, _) = volt_to_fea(&attach("65535", "1")).unwrap();
    assert_eq!(text.matches("ligComponent").count(), 65_534);
}

/// Long projects of every kind, and many lookup names that clean up to the same text, convert
/// in time that grows with the project, not with its square.
#[test]
fn volt_long_projects_convert_in_linear_time() {
    const N: usize = 50_000;
    let start = std::time::Instant::now();
    let lines = |line: &dyn Fn(usize) -> String| -> String { (0..N).map(line).collect() };
    let lookup =
        |name: &str, body: &str| format!("DEF_LOOKUP \"{name}\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\nIN_CONTEXT\nEND_CONTEXT\n{body}\n");
    let sub = |body: String| format!("AS_SUBSTITUTION\n{body}END_SUBSTITUTION");
    let glyphs = |prefix: &str| -> String { (0..N).map(|i| format!("GLYPH \"{prefix}{i}\" ")).collect() };
    let projects = [
        // Many groups, lookups, scripts with features, and anchors on one glyph.
        lines(&|i| format!("DEF_GROUP \"g{i}\" ENUM GLYPH \"a\" END_ENUM END_GROUP\n")),
        lines(&|i| lookup(&format!("l{i}"), &sub("SUB GLYPH \"a\"\nWITH GLYPH \"b\"\nEND_SUB\n".to_string()))),
        lookup("l0", &sub("SUB GLYPH \"a\"\nWITH GLYPH \"b\"\nEND_SUB\n".to_string()))
            + &lines(&|i| {
                format!(
                    "DEF_SCRIPT TAG \"s{i}\" DEF_LANGSYS TAG \"dflt\" DEF_FEATURE NAME \"f\" TAG \"f{i}\" LOOKUP \"l0\" END_FEATURE END_LANGSYS END_SCRIPT\n"
                )
            }),
        lines(&|i| format!("DEF_ANCHOR \"a{i}\" ON 1 GLYPH base COMPONENT 1 AT POS END_POS END_ANCHOR\n")),
        // One lookup of many alternates, of many pairs, attaching to many bases, and cursive.
        lookup("alt", &sub(lines(&|i| format!("SUB GLYPH \"g{}\"\nWITH GLYPH \"g{i}.alt\"\nEND_SUB\n", i / 2)))),
        lookup(
            "kern",
            &format!(
                "AS_POSITION\nADJUST_PAIR\n{}SECOND GLYPH \"V\"\n{}END_ADJUST\nEND_POSITION",
                lines(&|i| format!("FIRST GLYPH \"g{i}\"\n")),
                lines(&|i| format!("{} 1 BY POS ADV -1 END_POS POS END_POS\n", i + 1))
            ),
        ),
        lookup("mark", &format!("AS_POSITION\nATTACH {}TO GLYPH \"m\" AT ANCHOR \"top\"\nEND_ATTACH\nEND_POSITION", glyphs("b")))
            + "DEF_ANCHOR \"MARK_top\" ON 1 GLYPH m COMPONENT 1 AT POS END_POS END_ANCHOR\n"
            + &lines(&|i| format!("DEF_ANCHOR \"top\" ON 2 GLYPH b{i} COMPONENT 1 AT POS DX 1 END_POS END_ANCHOR\n")),
        lookup("curs", &format!("AS_POSITION\nATTACH_CURSIVE EXIT {} ENTER {} END_ATTACH\nEND_POSITION", glyphs("c"), glyphs("c")))
            + &lines(&|i| {
                format!(
                    "DEF_ANCHOR \"entry\" ON 3 GLYPH c{i} COMPONENT 1 AT POS END_POS END_ANCHOR\n\
                     DEF_ANCHOR \"exit\" ON 3 GLYPH c{i} COMPONENT 1 AT POS DX 9 END_POS END_ANCHOR\n"
                )
            }),
    ];
    for project in &projects {
        volt_to_fea(project).unwrap_or_else(|e| panic!("{e}: {:.200}", project));
    }
    let (text, _) = volt_to_fea(projects.get(7).unwrap()).unwrap();
    assert_eq!(text.matches("pos cursive").count(), N);
    // Lookup names that differ only in characters feature code cannot hold all clean up to
    // `l_`; the names given stay short.
    let names = lines(&|i| {
        let c = char::from_u32(0x2_0000 + u32::try_from(i).unwrap()).unwrap();
        lookup(&format!("l{c}"), &sub("SUB GLYPH \"a\"\nWITH GLYPH \"b\"\nEND_SUB\n".to_string()))
    });
    let (text, _) = volt_to_fea(&names).unwrap();
    let defined: Vec<&str> = text.lines().filter(|l| l.starts_with("lookup l_")).collect();
    assert_eq!(defined.len(), N);
    assert!(defined.iter().all(|l| l.len() < 40), "{:?}", defined.iter().max_by_key(|l| l.len()));
    assert!(start.elapsed() < std::time::Duration::from_secs(30), "{:?}", start.elapsed());
}

/// fontTools' own conversions of two real projects, when the corpus is fetched.
#[test]
fn volt_corpus_projects_equal_the_reference_conversion() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fonttools/Tests/voltLib/data");
    for name in ["Nutso", "NamdhinggoSIL1006"] {
        let (Ok(vtp), Ok(expected)) =
            (std::fs::read_to_string(dir.join(format!("{name}.vtp"))), std::fs::read_to_string(dir.join(format!("{name}.fea"))))
        else {
            eprintln!("skipped: corpus not fetched");
            return;
        };
        let (text, _) = volt_to_fea(&vtp).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(text, expected, "{name}");
    }
}

#[test]
fn volt_advance_adjustments_and_comment_lines_survive() {
    let text = fea(concat!(
        "DEF_LOOKUP \"sup\" PROCESS_BASE PROCESS_MARKS ALL DIRECTION LTR\nCOMMENTS \"first\\nsub a by b;\"\nIN_CONTEXT\nEND_CONTEXT\n",
        "AS_POSITION\nADJUST_SINGLE GLYPH \"one\" BY POS ADV -30 ADJUST_BY 2 AT 12 END_POS\nEND_ADJUST\nEND_POSITION",
    ));
    assert_eq!(
        text,
        concat!(
            "\n# Lookups\nlookup sup {\n    # first\n    # sub a by b;\n",
            "    pos one <0 0 -30 0 <device NULL> <device NULL> <device 12 2> <device NULL>>;\n} sup;\n",
        )
    );
}

#[test]
fn volt_contexts_repeated_for_every_pair_count_against_the_limit() {
    // 4,000 pairs in a context of 4,000 glyphs: 16 million names from 200 KB.
    let glyphs: String = (0..4_000).map(|i| format!("GLYPH \"g{i}\" ")).collect();
    let first: String = (0..4_000).map(|i| format!("FIRST GLYPH \"g{i}\"\n")).collect();
    let pairs: String = (1..=4_000).map(|i| format!("{i} 1 BY POS ADV -1 END_POS POS END_POS\n")).collect();
    let project = format!(
        "DEF_LOOKUP \"k\" IN_CONTEXT LEFT ENUM {glyphs} END_ENUM END_CONTEXT\nAS_POSITION ADJUST_PAIR\n{first}SECOND GLYPH \"V\"\n{pairs}END_ADJUST END_POSITION"
    );
    assert!(matches!(volt_to_fea(&project), Err(TablesError::TooLarge { .. })));
}

#[test]
fn volt_projects_on_one_line_are_read_in_linear_time_and_keep_their_columns() {
    let start = std::time::Instant::now();
    let mut project: String = (0..200_000).map(|i| format!("DEF_GLYPH \"é{i}\" ID {i} END_GLYPH ")).collect();
    volt_to_fea(&project).unwrap();
    assert!(start.elapsed() < std::time::Duration::from_secs(30), "{:?}", start.elapsed());
    let columns = project.chars().count();
    project.push('?');
    let e = volt_to_fea(&project).unwrap_err().to_string();
    assert!(e.starts_with(&format!("<volt>:1:{}: Unexpected character", columns + 1)), "{e}");
}
