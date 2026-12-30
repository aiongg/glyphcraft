//! P12.layout.1: the standard variable syntax in a static font made at a location of the design,
//! and the location forms fea-rs does not read. A static font's code gives the tables of the same
//! code with the numbers written out, byte for byte.

use crate::*;

const WGHT: Tag = Tag::new(b"wght");

/// One axis, `wght` 400 to 700, with a value's locations joined by straight lines.
struct Wght {
    axes: Vec<Axis>,
}

impl Wght {
    fn new() -> Self {
        let axis = Axis { tag: WGHT, name: "Weight".into(), min: 400.0, default: 400.0, max: 700.0, hidden: false, mapping: Vec::new() };
        Self { axes: vec![axis] }
    }
}

impl FeaVariations for Wght {
    fn axes(&self) -> &[Axis] {
        &self.axes
    }
    fn master_locations(&self) -> &[Location] {
        &[]
    }
    fn number_value(&self, _: &str, _: &Location) -> Option<f64> {
        None
    }
    fn resolve(&self, values: &[(Location, f64)]) -> Result<Metric, String> {
        let mut points: Vec<(f64, f64)> = values.iter().map(|(l, v)| (l.0.first().map_or(0.0, |(_, c)| *c), *v)).collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        if points.iter().any(|(at, _)| !(0.0..=1.0).contains(at)) {
            return Err("a location outside the axis".into());
        }
        let Some((_, default)) = points.first().copied().filter(|(at, _)| *at == 0.0) else {
            return Err("no value at the default location".into());
        };
        let deltas = (1..points.len())
            .map(|i| {
                let end = points.get(i + 1).map_or(points[i].0, |next| next.0);
                (Region(vec![RegionAxis { axis: WGHT, start: points[i - 1].0, peak: points[i].0, end }]), (points[i].1 - default) as i16)
            })
            .filter(|(_, delta)| *delta != 0)
            .collect();
        Ok(Metric { default: default as i16, deltas })
    }
}

const NAMES: &str = ".notdef a b c d x y acute";

fn order() -> GlyphOrder {
    GlyphOrder::new(NAMES.split_whitespace().map(String::from).collect()).unwrap()
}

/// `code` as the static font at `wght` (user units) compiles it; `None`: a font without axes.
fn at(code: &str, wght: Option<f64>) -> Result<Compiled, Vec<Diagnostic>> {
    let files = VirtualFiles::new("features.fea", code).unwrap();
    let (order, design, variations) = (order(), [(WGHT, wght.unwrap_or(0.0))], Wght::new());
    let mut request = CompileRequest::new(&files, &order);
    request.instance = wght.map(|_| Instance { variations: &variations, design: &design });
    compile(&request)
}

fn variable(code: &str) -> Result<Compiled, Vec<Diagnostic>> {
    let files = VirtualFiles::new("features.fea", code).unwrap();
    let (order, variations) = (order(), Wght::new());
    let mut request = CompileRequest::new(&files, &order);
    request.variations = Some(&variations);
    compile(&request)
}

fn good(result: Result<Compiled, Vec<Diagnostic>>) -> Compiled {
    result.unwrap_or_else(|d| panic!("{d:#?}"))
}

/// The layout tables of `code` at `wght` are those of `plain`, a font without axes.
fn same(code: &str, wght: f64, plain: &str) {
    let (made, want) = (good(at(code, Some(wght))), good(at(plain, None)));
    assert_eq!((made.gsub, made.gpos, made.gdef), (want.gsub, want.gpos, want.gdef), "{code}\nat {wght}");
}

/// The lookups of each `GSUB` and `GPOS` feature.
fn lookups(c: &Compiled) -> Vec<(String, usize)> {
    c.features.iter().map(|f| (f.tag.to_string(), f.lookups)).collect()
}

fn fails_with(result: Result<Compiled, Vec<Diagnostic>>, needle: &str) -> Vec<Diagnostic> {
    let found = result.expect_err("expected an error");
    assert!(found.iter().any(|d| d.is_error() && d.message.contains(needle)), "no `{needle}` in {found:#?}");
    found
}

#[test]
fn variable_values_in_rules_are_numbers_at_the_static_fonts_location() {
    let code = "feature kern { pos a b (-40 wght=700:-80); pos a <0 0 (10 wght=1n:30) 0>; } kern;";
    for (wght, pair, single) in [(400.0, -40, 10), (550.0, -60, 20), (700.0, -80, 30)] {
        same(code, wght, &format!("feature kern {{ pos a b {pair}; pos a <0 0 {single} 0>; }} kern;"));
    }
    // An instance past the end of the axis gets what the variable font gives there.
    same(code, 900.0, "feature kern { pos a b -80; pos a <0 0 30 0>; } kern;");
    // No device table and no variation store is left behind, also where the value is constant.
    let c = good(at("feature kern { pos a b (5 wght=700:5); pos a (7); } kern;", Some(550.0)));
    assert!(c.gdef.is_none());
}

#[test]
fn anchors_and_named_records_are_fixed_at_the_location() {
    same(
        "markClass acute <anchor (0 wght=700:20) 500> @TOP;\n\
         anchorDef (<120 20> wght=700:<140 60>) TOP_B;\n\
         valueRecordDef (<0 0 20 0> wght=700:<4 0 40 0>) WIDE;\n\
         feature mark { pos base a <anchor (<250 500> wght=700:<300 520>)> mark @TOP; pos base b <anchor TOP_B> mark @TOP;\n\
         pos x base c <anchor (100 wght=700:200) 500> mark @TOP' y; } mark;\n\
         feature cpsp { pos a <WIDE>; } cpsp;",
        550.0,
        "markClass acute <anchor 10 500> @TOP;\n\
         anchorDef 130 40 TOP_B;\n\
         valueRecordDef <2 0 30 0> WIDE;\n\
         feature mark { pos base a <anchor 275 510> mark @TOP; pos base b <anchor TOP_B> mark @TOP;\n\
         pos x base c <anchor 150 500> mark @TOP' y; } mark;\n\
         feature cpsp { pos a <WIDE>; } cpsp;",
    );
}

#[test]
fn a_value_per_location_is_a_variable_value_per_component() {
    let names = "locationDef wght=700 @bold;\n";
    for (whole, parts) in [
        ("pos a (<0 0 20 0> wght=700:<0 0 40 0>);", "pos a <0 0 (20 wght=700:40) 0>;"),
        ("pos a (<1 -2 3 4> @bold:<5 -6 7 8>);", "pos a <(1 wght=700:5) (-2 wght=700:-6) (3 wght=700:7) (4 wght=700:8)>;"),
        ("pos a (wght = 400 : <1 0 3 0> wght=700d:<5 0 3 0>);", "pos a <(1 wght=1n:5) 0 3 0>;"),
        ("pos cursive a <anchor (<10 20> wght=700:<30 20>)> <anchor NULL>;", "pos cursive a <anchor (10 wght=700:30) 20> <anchor NULL>;"),
    ] {
        let code = |rule: &str| format!("{names}feature test {{ {rule} }} test;");
        let (whole, parts) = (good(variable(&code(whole))), good(variable(&code(parts))));
        assert_eq!((whole.gpos, whole.gdef), (parts.gpos, parts.gdef));
    }
}

#[test]
fn a_nudged_location_is_the_next_one_on_the_axis() {
    // 10 up to 600, 50 from the next step on.
    let code = "locationDef wght=600u+ @after;\nfeature kern { pos a b (10 wght=600:10 @after:50 wght=700:50); } kern;";
    good(variable(code));
    same(code, 600.0, "feature kern { pos a b 10; } kern;");
    same(code, 601.0, "feature kern { pos a b 50; } kern;");
    // In a table block too, and downwards.
    let table = "table OS/2 { XHeight (500 wght=0.5n-:500 wght=0.5n:520 wght=700:520); } OS/2;";
    for (wght, height) in [(549.0, 500), (550.0, 520)] {
        assert_eq!(good(at(table, Some(wght))).os2.x_height, Some(height), "{wght}");
    }
    fails_with(variable("feature kern { pos a b (10 wght=700u+:50); } kern;"), "past the end of the axis");
    fails_with(variable("feature kern { pos a b (10 wght=600+:50); } kern;"), "a location is written");
}

const HEAVY: &str = "conditionset heavy { wght 600 700; } heavy;\n";

#[test]
fn a_variation_block_applies_where_its_conditions_hold() {
    let code = format!(
        "feature ss01 {{ sub c by d; }} ss01;\n{HEAVY}variation ss01 heavy {{ sub a by b; }} ss01;\nvariation rvrn heavy {{ sub x by y; }} rvrn;"
    );
    let on = "feature ss01 { sub c by d; } ss01;\nfeature ss01 { sub a by b; } ss01;\nfeature rvrn { sub x by y; } rvrn;";
    // Both ends of the range count, as in the variable font.
    for wght in [600.0, 650.0, 700.0] {
        same(&code, wght, on);
    }
    for wght in [400.0, 599.0] {
        let c = good(at(&code, Some(wght)));
        assert_eq!(lookups(&c), [("ss01".to_string(), 1)], "{wght}");
        assert_eq!(c.gsub.as_deref().and_then(|b| b.get(..4)), Some(&[0, 1, 0, 0][..]), "a table without feature variations");
    }
    let only = format!("{HEAVY}variation rvrn heavy {{ sub a by b; }} rvrn;");
    assert!(good(at(&only, Some(400.0))).gsub.is_none());
    same(&only, 700.0, "feature rvrn { sub a by b; } rvrn;");
    let kern = format!("feature kern {{ pos a b -10; }} kern;\n{HEAVY}variation kern heavy {{ pos a c (-20 wght=700:-40); }} kern;");
    same(&kern, 700.0, "feature kern { pos a b -10; } kern;\nfeature kern { pos a c -40; } kern;");
}

/// The rules of a `variation` block are written for fea-rs as those of a feature block are.
#[test]
fn a_variation_block_compiles_as_a_feature_block_does() {
    let bodies = [
        // In-line rules that clash: one glyph, a ligature, several glyphs, alternates.
        "sub x a' by b; sub y [d a]' by c;",
        "sub x a' b' by c; sub y a' [b d]' by x;",
        "sub x a' by b c; sub y [d a]' by c b;",
        "sub x a' from [b c];",
        "sub x a' from [b c]; sub y [d a]' by c b;",
        "@B = [b]; sub a by [b]; sub c by @B; rsub a by b;",
        // The flags and the script in force, a lookup block of two parts, the word `mark`.
        "lookupflag IgnoreMarks; script latn; sub a by b;",
        "lookupflag IgnoreMarks; script cyrl; sub a by b;",
        "lookupflag IgnoreMarks; language DEU exclude_dflt; sub a by b;",
        "lookup L useExtension { sub a by b; script latn; sub c by d; } L;",
        "lookup mark { sub a by b; } mark; sub c by d;",
    ];
    for body in bodies {
        let code = |open: &str| format!("languagesystem latn dflt;\n{HEAVY}{open} {{ {body} }} ss01;");
        same(&code("variation ss01 heavy"), 700.0, &format!("languagesystem latn dflt; feature ss01 {{ {body} }} ss01;"));
        good(variable(&code("variation ss01 heavy")));
    }
    // An included file is part of the block here too.
    let mut files = VirtualFiles::new("features.fea", &format!("{HEAVY}variation ss01 heavy {{ sub x a' by b; include(rule.fea); }} ss01;")).unwrap();
    files.insert("rule.fea", "sub y [d a]' by c;").unwrap();
    let (order, variations) = (order(), Wght::new());
    let c = good(compile(&CompileRequest { variations: Some(&variations), ..CompileRequest::new(&files, &order) }));
    let written = good(variable(&format!("{HEAVY}variation ss01 heavy {{ sub x a' by b; sub y [d a]' by c; }} ss01;")));
    assert_eq!(c.gsub, written.gsub);
}

/// The lookups `ss01` lists for each language system of the `GSUB` table `bytes` that has it, first
/// without conditions, then in the first feature variation record.
fn by_system(bytes: &[u8]) -> std::collections::BTreeMap<String, [Vec<u16>; 2]> {
    use read_fonts::{FontData, FontRead};
    let gsub = read_fonts::tables::gsub::Gsub::read(FontData::new(bytes)).unwrap();
    let (scripts, features) = (gsub.script_list().unwrap(), gsub.feature_list().unwrap());
    let mut varied = std::collections::BTreeMap::new();
    if let Some(variations) = gsub.feature_variations().transpose().unwrap() {
        let record = &variations.feature_variation_records()[0];
        let table = record.feature_table_substitution(variations.offset_data()).unwrap().unwrap();
        for s in table.substitutions() {
            let feature = s.alternate_feature(table.offset_data()).unwrap();
            varied.insert(s.feature_index(), feature.lookup_list_indices().iter().map(|i| i.get()).collect::<Vec<u16>>());
        }
    }
    let mut out = std::collections::BTreeMap::new();
    for record in scripts.script_records() {
        let script = record.script(scripts.offset_data()).unwrap();
        let mut systems = Vec::new();
        if let Some(system) = script.default_lang_sys() {
            systems.push(("dflt".to_string(), system.unwrap()));
        }
        for language in script.lang_sys_records() {
            systems.push((language.lang_sys_tag().to_string().trim_end().to_string(), language.lang_sys(script.offset_data()).unwrap()));
        }
        for (language, system) in systems {
            let required = Some(system.required_feature_index()).filter(|i| *i != u16::MAX);
            for index in system.feature_indices().iter().map(|i| i.get()).chain(required) {
                let feature = &features.feature_records()[usize::from(index)];
                assert_eq!(feature.feature_tag().to_string(), "ss01");
                let plain: Vec<u16> = feature.feature(features.offset_data()).unwrap().lookup_list_indices().iter().map(|i| i.get()).collect();
                let there = varied.get(&index).unwrap_or(&plain).clone();
                out.insert(format!("{}/{language}", record.script_tag()), [plain, there]);
            }
        }
    }
    out
}

/// Each language system has in a condition what the same rules in a feature block give it, whatever
/// the others have.
#[test]
fn each_language_of_a_variation_block_has_its_own_lookups() {
    let systems = "languagesystem DFLT dflt; languagesystem latn dflt; languagesystem latn DEU;";
    let bodies = [
        "script latn; language DEU; sub a by b; language TRK; sub a by c;",
        "script latn; language DEU TRK; sub a by b; language FRA; sub a by c;",
        "script latn; language DEU TRK exclude_dflt; sub a by b;",
        "sub x by y; script latn; sub y by x; language DEU; sub a by b; language TRK exclude_dflt; sub a by c;",
        // A language that is not declared takes the rules before any statement; one named twice.
        "sub x by y; language TRK; sub a by b;",
        "script latn; language TRK; sub a by b; language DEU; sub a by c; language TRK; sub c by d;",
        "script latn; language DEU required; sub a by b; language TRK; sub a by c;",
        "script cyrl; sub a by b; script latn; language DEU; lookup L { sub a by c; } L; language TRK; lookup L;",
    ];
    // Before the block: nothing, rules every language system has, and rules that one has more of.
    let before = ["", "feature ss01 { sub d by a; } ss01;", "feature ss01 { sub d by a; script latn; language TRK; sub b by d; } ss01;"];
    for body in bodies {
        for before in before {
            let varied = format!("{systems}\n{HEAVY}{before}\nvariation ss01 heavy {{ {body} }} ss01;");
            let plain = format!("{systems}\n{before}\nfeature ss01 {{ {body} }} ss01;");
            same(&varied, 700.0, &plain);
            let want = by_system(&good(at(&plain, None)).gsub.unwrap());
            let ordinary = good(at(&format!("{systems}\n{before}"), None)).gsub.map(|b| by_system(&b)).unwrap_or_default();
            let made = by_system(&good(variable(&varied)).gsub.unwrap());
            for (system, [_, there]) in &made {
                assert_eq!(Some(there), want.get(system).map(|[plain, _]| plain), "{system} of {varied}");
            }
            assert_eq!(made.keys().collect::<Vec<_>>(), want.keys().collect::<Vec<_>>(), "{varied}");
            for (system, [plain, _]) in &made {
                let alone = ordinary.get(system).map(|[plain, _]| plain.clone()).unwrap_or_default();
                assert_eq!(plain, &alone, "{system} of {varied}");
            }
        }
    }
}

#[test]
fn language_systems_are_kept_apart_without_a_trace() {
    let body = "script latn; language DEU; pos a 10; language TRK; pos a 20;";
    let code = |tag: &str, body: &str| format!("{HEAVY}variation {tag} heavy {{ {body} }} {tag};");
    // Positioning alone makes no `GSUB`, and nothing in the features has a tag or lookup made here.
    let c = good(variable(&code("kern", body)));
    assert!(c.gsub.is_none());
    assert_eq!(c.features.iter().map(|f| f.tag.to_string()).collect::<Vec<_>>(), ["kern", "kern"]);
    same(&code("kern", body), 700.0, &format!("feature kern {{ {body} }} kern;"));
    // One number is a vertical advance in these, but not in a lookup block of theirs.
    for body in [body, "script latn; language DEU; enum pos [a b] c -10; pos c' 5 d; language TRK; lookup L { pos a 20; } L; pos a <1 2 3 4>;"] {
        same(&code("vkrn", body), 700.0, &format!("feature vkrn {{ {body} }} vkrn;"));
    }
    // At a location where nothing applies the languages are still there, without the feature.
    assert!(good(at(&code("kern", body), Some(400.0))).gpos.is_none());
    let both = format!("feature ss01 {{ sub a by b; }} ss01;\n{}", code("ss02", "script latn; language DEU; sub a by c;"));
    let c = good(at(&both, Some(400.0)));
    assert_eq!(count(c.gsub.as_deref().unwrap(), b"DEU "), 1);
    assert_eq!(lookups(&c), [("ss01".to_string(), 1)]);
    // The names and tags made here are ones the code does not have; the debug information has none.
    let taken = format!(
        "lookup keeps_apart_s0 {{ sub c by d; }} keeps_apart_s0;\nfeature x000 {{ sub a by b; }} x000;\n{}",
        code("ss01", "language DEU; sub a by c; language TRK; sub a by d;")
    );
    let files = VirtualFiles::new("features.fea", &taken).unwrap();
    let (order, variations) = (order(), Wght::new());
    let c = good(compile(&CompileRequest { variations: Some(&variations), debug_lookups: true, ..CompileRequest::new(&files, &order) }));
    let names: Vec<_> = c.lookup_debug.unwrap().gsub.into_iter().map(|origin| origin.name).collect();
    assert_eq!(names, [Some("keeps_apart_s0".to_string()), None, None, None]);
    assert_eq!(c.features.iter().map(|f| f.tag.to_string()).collect::<Vec<_>>(), ["ss01", "ss01", "x000"]);
}

#[test]
fn what_keeps_language_systems_apart_counts_against_the_size_of_the_code() {
    let code = format!("{HEAVY}variation ss01 heavy {{ script latn; language DEU; sub a by b; language TRK; sub a by c; }} ss01;");
    let files = VirtualFiles::new("features.fea", &code).unwrap();
    let (order, variations) = (order(), Wght::new());
    let limited = |room: usize| {
        let limits = Limits { text_bytes: code.len() + room, ..Limits::default() };
        compile(&CompileRequest { variations: Some(&variations), limits, ..CompileRequest::new(&files, &order) })
    };
    fails_with(limited(300), "grows too large");
    good(limited(10_000));
}

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    haystack.windows(needle.len()).filter(|w| *w == needle).count()
}

#[test]
fn the_first_condition_set_that_holds_is_the_one_applied() {
    // As a shaper reads the variable font's records, in the order the code uses the sets.
    let code = "conditionset heavy { wght 600 700; } heavy;\nconditionset any { wght 400 700; } any;\n\
                variation ss01 any { sub a by b; } ss01;\nvariation ss02 heavy { sub c by d; } ss02;\nvariation ss03 any { sub x by y; } ss03;";
    assert_eq!(lookups(&good(at(code, Some(650.0)))), [("ss01".to_string(), 1), ("ss03".to_string(), 1)]);
}

#[test]
fn a_variation_block_without_conditions_always_applies() {
    let code = "variation ss01 NULL { sub a by b; } ss01;";
    for wght in [None, Some(400.0), Some(700.0)] {
        assert_eq!(good(at(code, wght)).gsub, good(at("feature ss01 { sub a by b; } ss01;", None)).gsub);
    }
}

#[test]
fn a_lookup_named_in_a_block_that_does_not_apply_can_be_called() {
    let code = format!("{HEAVY}variation ss01 heavy {{ lookup swap {{ sub a by b; }} swap; }} ss01;\nfeature ss02 {{ lookup swap; }} ss02;");
    assert_eq!(lookups(&good(at(&code, Some(400.0)))), [("ss02".to_string(), 1)]);
}

#[test]
fn the_first_pass_reads_a_static_font_with_variable_code() {
    // A `variation` block does not declare its feature, so the generated kerning is still made.
    let code = format!("{HEAVY}variation kern heavy {{ pos a b (-20 wght=700:-40); }} kern;\nvariation ss01 heavy {{ sub a by b; }} ss01;");
    let files = VirtualFiles::new("features.fea", &code).unwrap();
    let (order, design, variations) = (order(), [(WGHT, 400.0)], Wght::new());
    let mut request = CompileRequest::new(&files, &order);
    request.instance = Some(Instance { variations: &variations, design: &design });
    let first = first_pass(&request).unwrap_or_else(|d| panic!("{d:#?}"));
    assert!(first.features.is_empty() && first.gsub.is_none(), "{first:#?}");
}

#[test]
fn a_font_without_axes_refuses_variable_code() {
    for rule in [
        "pos a b (-40 wght=700:-80);",
        "pos a (<0 0 1 0> wght=700:<0 0 2 0>);",
        "pos cursive a <anchor (<1 2> wght=700:<3 4>)> <anchor NULL>;",
        "pos a b (-40 wght=600n+:-80);",
    ] {
        fails_with(at(&format!("feature kern {{ {rule} }} kern;"), None), "variable font");
    }
    fails_with(at(&format!("{HEAVY}variation ss01 heavy {{ sub a by b; }} ss01;"), None), "variable font");
}

#[test]
fn axes_a_variable_font_cannot_have_matter_to_variable_code_only() {
    let mut variations = Wght::new();
    let again = variations.axes[0].clone();
    variations.axes.push(again);
    let run = |code: &str| {
        let files = VirtualFiles::new("features.fea", code).unwrap();
        let order = order();
        let mut request = CompileRequest::new(&files, &order);
        request.instance = Some(Instance { variations: &variations, design: &[] });
        compile(&request)
    };
    assert!(run("feature kern { pos a b -40; } kern;").is_ok());
    fails_with(run("feature kern { pos a b (-40 wght=700:-80); } kern;"), "listed twice");
}

#[test]
fn errors_name_the_place_in_the_code_as_written() {
    let code = "feature kern {\n pos a b (10 wght=700:30); pos c b (<1 0 0 0> wght=700:<2 0 0 0>);\n pos qqq b 5;\n} kern;\ntable hhea { CaretSlopeRise x; } hhea;";
    // The statement pass and fea-rs both read the text with the values rewritten.
    let found = fails_with(at(code, Some(550.0)), "CaretSlopeRise");
    assert_eq!(code.get(found[0].span.clone()), Some("CaretSlopeRise x;"));
    let code = code.replace("CaretSlopeRise x", "CaretSlopeRise 1");
    let found = at(&code, Some(550.0)).expect_err("a glyph the font does not have");
    assert!(found.iter().any(|d| code.get(d.span.clone()) == Some("qqq")), "{found:#?}");
    for (value, needle) in [
        ("(10 opsz=12:30)", "no axis `opsz`"),
        ("(wght=600:10 wght=700:30)", "default location"),
        ("(10 @heavy:30)", "no location is named `@heavy`"),
        ("(10 wght=900:30)", "outside the axis"),
        ("(<1 2> wght=700:<3 4>)", "a value record given per location"),
        ("(<1 2 3 4> wght=700:5)", "a value record given per location"),
        ("(<1 2 3 4> <5 6 7 8>)", "default value twice"),
        ("(<1 2 3 99999>)", "outside -32768 to 32767"),
    ] {
        let code = format!("feature kern {{ pos a {value}; }} kern;");
        let found = fails_with(at(&code, Some(550.0)), needle);
        assert_eq!(code.get(found[0].span.clone()), Some(value));
    }
}

#[test]
fn hostile_variable_code_fails_with_a_message() {
    let deep = format!("feature kern {{ pos a {}5; }} kern;", "(".repeat(50));
    let locations: String = (1..=20_000).map(|i| format!("wght={}n:2 ", f64::from(i) / 20_000.0)).collect();
    let long = format!("feature kern {{ pos a (1 {locations}); }} kern;");
    let axes: String = (0..300).map(|i| format!("a{i:03}=1,")).collect();
    let many_axes = format!("feature kern {{ pos a (1 {axes}wght=700:2); }} kern;");
    for code in [
        "feature kern { pos a (; } kern;",
        "feature kern { pos a (); } kern;",
        "feature kern { pos a (<); } kern;",
        "feature kern { pos a (<>); } kern;",
        "feature kern { pos a (<1 2 3 4> wght=700:); } kern;",
        "feature kern { pos a (<1 2 3 4> wght=700); } kern;",
        "feature kern { pos a (wght=1e999n+:4); } kern;",
        "feature kern { pos a (1 wght=+:4); } kern;",
        "feature kern { pos a <anchor (<1 2 3 4>)>; } kern;",
        "feature kern { sub a (b) by c; } kern;",
        "conditionset x { wght 700 600; } x; variation kern x { pos a (1 wght=700:2",
        "conditionset x { wght 100 900; } x;",
        "conditionset x { opsz 1 2; } x;",
        "variation kern x { pos a 1; } kern;",
        "locationDef wght=1e300 @x; feature kern { pos a (1 @x:2); } kern;",
        "anchorDef (<1 2>",
        deep.as_str(),
        long.as_str(),
        many_axes.as_str(),
    ] {
        for result in [at(code, None), at(code, Some(550.0)), variable(code)] {
            let found = result.expect_err(code);
            assert!(!found.iter().any(|d| d.message.contains("please report")), "{code}: {found:#?}");
        }
    }
}

/// Condition sets and design coordinates on an axis with a map give the tables that the normalized places give, which are
/// those of the axis from 400 to 700 without a map.
#[test]
fn feature_code_reads_every_axis_map_as_the_font_does() {
    let compiled = |mapping: &[(f64, f64)], code: &str, design: Option<f64>| {
        let files = VirtualFiles::new("features.fea", code).unwrap();
        let (order, mut variations) = (order(), Wght::new());
        variations.axes[0].mapping = mapping.to_vec();
        let design = design.map(|d| [(WGHT, d)]);
        let mut request = CompileRequest::new(&files, &order);
        match &design {
            Some(design) => request.instance = Some(Instance { variations: &variations, design }),
            None => request.variations = Some(&variations),
        }
        let c = good(compile(&request));
        (c.gsub, c.gpos, c.gdef)
    };
    let set = |from: f64, to: f64| format!("conditionset part {{ wght {from} {to}; }} part;\nvariation rvrn part {{ sub a by b; }} rvrn;");
    let pair = |at: &str| format!("feature kern {{ pos a b (-40 wght={at}:-80); }} kern;");
    // The map, with 100 halfway in design values; a condition set on it, and what it is on the axis without a map.
    type Case<'a> = (&'a [(f64, f64)], (f64, f64), (f64, f64));
    let cases: [Case<'_>; 9] = [
        (&[(400.0, 40.0), (700.0, 160.0)], (550.0, 700.0), (550.0, 700.0)),
        (&[(400.0, 160.0), (700.0, 40.0)], (550.0, 700.0), (550.0, 700.0)),
        (&[(300.0, 40.0), (450.0, 40.0), (700.0, 160.0)], (425.0, 575.0), (400.0, 550.0)),
        (&[(300.0, 160.0), (450.0, 160.0), (700.0, 40.0)], (425.0, 575.0), (400.0, 550.0)),
        (&[(400.0, 40.0), (600.0, 160.0), (800.0, 160.0)], (500.0, 650.0), (550.0, 700.0)),
        (&[(400.0, 160.0), (600.0, 40.0), (800.0, 40.0)], (500.0, 650.0), (550.0, 700.0)),
        (&[(400.0, 40.0), (500.0, 100.0), (600.0, 100.0), (700.0, 160.0)], (525.0, 575.0), (550.0, 550.0)),
        (&[(400.0, 160.0), (500.0, 100.0), (600.0, 100.0), (700.0, 40.0)], (525.0, 575.0), (550.0, 550.0)),
        // Points outside the axis.
        (&[(100.0, 0.0), (400.0, 40.0), (700.0, 160.0), (900.0, 400.0)], (550.0, 700.0), (550.0, 700.0)),
    ];
    for (map, (from, to), (plain_from, plain_to)) in cases {
        assert_eq!(compiled(map, &set(from, to), None), compiled(&[], &set(plain_from, plain_to), None), "{map:?}: {from} to {to}");
        assert_eq!(compiled(map, &pair("100d"), None), compiled(&[], &pair("0.5n"), None), "{map:?}: a value at 100d");
        let (constant, number) = ("feature kern { pos a b (-40 wght=100d:-40); } kern;", "feature kern { pos a b -40; } kern;");
        assert_eq!(compiled(map, constant, None), compiled(&[], number, None), "{map:?}: one value everywhere");
        assert_eq!(compiled(map, &pair("100d"), Some(100.0)), compiled(&[], &pair("550"), Some(550.0)), "{map:?}: a static font at 100");
        assert_eq!(compiled(map, &set(from, to), Some(100.0)), compiled(&[], &set(550.0, 700.0), Some(550.0)), "{map:?}: a set in a static font");
    }
}

/// The code read once for both passes gives what each pass gives on its own: a rule with a glyph the font is made
/// without, a mark filtering set and names in `GSUB`, variable values and conditions, warnings, and an error.
#[test]
fn a_prepared_request_gives_what_the_separate_passes_give() {
    let codes = [
        "feature liga { sub a by nowhere; } liga;",
        "feature liga { sub a by b; } liga;\ntable hhea { CaretOffset (wght=100:-5 wght=700:-9); } hhea;",
        "lookup L { sub a by d; } L;\nfeature ss01 { featureNames { name \"One\"; }; sub a by b; sub a gone by c; } ss01;
         feature calt { lookupflag UseMarkFilteringSet [acute]; sub [a b]' lookup L [x y]; } calt;
         feature kern { pos a b (wght=400:-10 wght=700:-30); pos c d (wght=400:-10 wght=700:-30); } kern;
         table hhea { CaretOffset (wght=400:-5 wght=700:-9); } hhea;",
        "conditionset heavy { wght 600 700; } heavy;\nfeature liga { sub x by y; } liga;
         variation rvrn heavy { sub a by b; } rvrn;\nfeature kern { pos a gone 5; # Automatic Code\n } kern;",
        "lookup L useExtension { sub a by d; } L;\nfeature ss01 { lookup L; } ss01;\nfeature kern { pos a b 5; } kern;",
    ];
    let value = Value { x_advance: Some((-20).into()), ..Value::default() };
    let pair = GlyphPair { left: GlyphId16::new(1), right: GlyphId16::new(5), value };
    let lookup = GeneratedLookup {
        class: String::new(),
        flags: LookupFlags::default(),
        filter_set: None,
        rules: GeneratedRules::Pair { glyph_pairs: vec![pair], class_pairs: Vec::new() },
        joined: false,
    };
    let key = |script: &[u8; 4]| FeatureKey { feature: Tag::new(b"kern"), script: Tag::new(script), language: Tag::new(b"dflt") };
    let generated = GeneratedLookups { lookups: vec![lookup], features: [(key(b"DFLT"), vec![0])].into(), ..GeneratedLookups::default() };
    let gone = LeftOutGlyph { name: "gone".into(), production_name: None, cid: None };
    let (order, design, variations) = (order().with_left_out([gone]), [(WGHT, 650.0)], Wght::new());
    for (code, places) in codes.into_iter().flat_map(|code| [(code, true), (code, false)]) {
        let files = VirtualFiles::new("features.fea", code).unwrap();
        let mut request = CompileRequest::new(&files, &order);
        request.instance = Some(Instance { variations: &variations, design: &design });
        request.debug_lookups = places;
        let with = CompileRequest { generated: Some(&generated), ..request };
        let separate = first_pass(&request).map(|first| (first, compile(&with)));
        let prepared = Prepared::new(&request).and_then(|p| Ok((p.first_pass()?, p.compile(Some(&generated)))));
        assert_eq!(prepared, separate, "places: {places}\n{code}");
    }
}
