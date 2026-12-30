//! Behaviour of queries on a synthetic font: every rule and operator, groups, the predicate
//! language, search, sidebar combination, list order, folders, missing glyphs and hostile input.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Annotation, ColorLabel, Component, Extra, Font, Layer, Path, PerAxis, Shape};
use serde_json::{Value, json};

use crate::*;

/// `Font::new` (`.notdef` with two paths, `space`, A–Z, a–z) plus `zero`, `A-cy` and an
/// unexported `x.ss01`, and a second master `m02`:
/// - A: two paths on m01, none on m02; tag `draft`; red label; a note.
/// - B: a component of A on m01, one path on m02.
/// - C: an annotation and a yellow layer label on m02 only.
/// - x: a stored category (`Symbol`) that differs from the glyph data's.
fn font() -> Font {
    let mut font = Font::new("Test");
    font.add_glyph("zero", vec![0x30], 600.0).unwrap();
    font.add_glyph("A-cy", vec![0x410], 600.0).unwrap();
    font.add_glyph("x.ss01", vec![], 600.0).unwrap();
    let mut m = font.masters[0].clone();
    m.id = "m02".into();
    m.name = "Bold".into();
    Arc::make_mut(&mut font.masters).push(m);
    for i in 0..font.glyphs.len() {
        let mut g = font.glyphs.get_mut_at(i).unwrap();
        g.layers.retain(|l| l.master == "m01");
        g.layers.push(Layer::new("m02", 600.0));
    }
    {
        let mut a = font.glyph_mut("A").unwrap();
        a.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        a.layers[0].shapes.push(Shape::Path(Path::rect(200.0, 0.0, 300.0, 100.0)));
        a.info.tags.push("draft".into());
        a.info.color = Some(ColorLabel::Index(0));
        a.info.note = "fix the apex".into();
    }
    {
        let mut b = font.glyph_mut("B").unwrap();
        b.layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
        b.layers[1].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
    }
    {
        let mut c = font.glyph_mut("C").unwrap();
        c.layers[1].info.annotations.push(Annotation {
            id: Default::default(),
            kind: "Text".into(),
            x: 0.0,
            y: 0.0,
            angle: 0.0,
            text: Some("check".into()),
            width: 0.0,
            extra: Extra::new(),
        });
        c.layers[1].info.color = Some(ColorLabel::Index(3));
    }
    {
        let mut x = font.glyph_mut("x").unwrap();
        x.info.category = Some("Symbol".into());
    }
    {
        let mut alt = font.glyph_mut("x.ss01").unwrap();
        alt.export = false;
    }
    font
}

fn data() -> GlyphData {
    GlyphData::new().unwrap()
}

fn select(font: &Font, data: &GlyphData, master: Option<&str>, selection: Selection) -> Vec<String> {
    Catalog::new(Env::new(font, data, master).unwrap()).select(&selection).unwrap()
}

fn with_expr(font: &Font, data: &GlyphData, master: Option<&str>, e: &Expr) -> Vec<String> {
    select(font, data, master, Selection { rules: Some(e.clone()), ..Selection::default() })
}

fn with_rules(font: &Font, data: &GlyphData, master: Option<&str>, tree: Value) -> Vec<String> {
    let tree = RuleTree::from_json(&tree).unwrap_or_else(|e| panic!("{tree}: {e}"));
    with_expr(font, data, master, &tree.compile().unwrap())
}

fn one(property: &str, op: &str, value: Value) -> Value {
    json!({"all": [{"property": property, "op": op, "value": value}]})
}

fn letters(range: std::ops::RangeInclusive<char>) -> Vec<String> {
    range.map(|c| c.to_string()).collect()
}

/// The font with a box in every master layer: a *have* number counts only what is drawn.
fn drawn(mut font: Font) -> Font {
    for i in 0..font.glyphs.len() {
        let Some(mut glyph) = font.glyphs.get_mut_at(i) else { continue };
        for layer in &mut glyph.layers {
            layer.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        }
    }
    font
}

#[test]
fn every_rule_and_operator() {
    let (font, data) = (font(), data());
    let total = font.glyphs.len();
    let mut upper = letters('A'..='Z');
    upper.push("A-cy".into());
    let exact: [(Value, Option<&str>, Vec<String>); 28] = [
        (one("glyphName", "is", json!("A")), None, vec!["A".into()]),
        (one("glyphName", "contains", json!("cy")), None, vec!["A-cy".into()]),
        (one("glyphName", "beginsWith", json!("x.")), None, vec!["x.ss01".into()]),
        (one("glyphName", "endsWith", json!("-cy")), None, vec!["A-cy".into()]),
        (one("glyphName", "matches", json!("[A-C]")), None, letters('A'..='C')),
        (one("countOfPaths", "==", json!(2)), None, vec![".notdef".into(), "A".into()]),
        (one("countOfComponents", ">=", json!(1)), None, vec!["B".into()]),
        (one("tags", "is", json!("draft")), None, vec!["A".into()]),
        (one("tags", "contains", json!("raf")), None, vec!["A".into()]),
        (one("tags", "beginsWith", json!("dr")), None, vec!["A".into()]),
        (one("tags", "endsWith", json!("ft")), None, vec!["A".into()]),
        (one("tags", "matches", json!("d.*")), None, vec!["A".into()]),
        (one("script", "is", json!("cyrillic")), None, vec!["A-cy".into()]),
        (one("script", "endsWith", json!("lic")), None, vec!["A-cy".into()]),
        (one("category", "is", json!("Number")), None, vec!["zero".into()]),
        (one("category", "is", json!("Number/Decimal Digit")), None, vec!["zero".into()]),
        (one("category", "is", json!("Separator")), None, vec![".notdef".into(), "space".into()]),
        (one("category", "is", json!("Letter/Uppercase")), None, upper.clone()),
        (one("case", "is", json!("upper")), None, upper.clone()),
        (one("exportGlyph", "is", json!(false)), None, vec!["x.ss01".into()]),
        (one("hasUnicode", "is", json!(false)), None, vec![".notdef".into(), "x.ss01".into()]),
        (one("hasAnnotations", "is", json!(true)), Some("m02"), vec!["C".into()]),
        (one("hasAnnotations", "is", json!(true)), Some("m01"), vec![]),
        (one("colorLabel", "is", json!(0)), None, vec!["A".into()]),
        (one("colorLabel", "is", json!("Red")), None, vec!["A".into()]),
        (one("layerColorLabel", "is", json!(3)), Some("m02"), vec!["C".into()]),
        (one("layerColorLabel", "is", json!("yellow")), None, vec![]),
        (one("custom", "is", json!("name == \"A\" OR \"draft\" in tags")), None, vec!["A".into()]),
    ];
    for (tree, master, want) in exact {
        assert_eq!(with_rules(&font, &data, master, tree.clone()), want, "{tree} on {master:?}");
    }
    // The negative operators leave out exactly what their positive form keeps.
    for (tree, left_out) in [
        (one("glyphName", "isNot", json!("A")), "A"),
        (one("tags", "isNot", json!("draft")), "A"),
        (one("tags", "doesNotContain", json!("raf")), "A"),
        (one("exportGlyph", "isNot", json!(false)), "x.ss01"),
        (one("colorLabel", "is", json!("notSet")), "A"),
        (one("colorLabel", "isNot", json!(0)), "A"),
        (one("custom", "isNot", json!("name == 'A'")), "A"),
        (one("countOfComponents", "<", json!(1)), "B"),
        (one("countOfComponents", "!=", json!(1)), "B"),
    ] {
        let got = with_rules(&font, &data, None, tree.clone());
        assert_eq!(got.len(), total - 1, "{tree}");
        assert!(!got.iter().any(|n| n == left_out), "{tree}");
    }
    let no_a = with_rules(&font, &data, None, one("glyphName", "doesNotContain", json!("a")));
    assert!(!no_a.contains(&"space".to_string()) && !no_a.contains(&"a".to_string()) && no_a.contains(&"A".to_string()));
    let lower = with_rules(&font, &data, None, one("category", "is", json!("Letter/Lowercase")));
    assert!(lower.contains(&"a".to_string()) && !lower.contains(&"x".to_string()), "x stores another category");
    let not_letters = with_rules(&font, &data, None, one("category", "isNot", json!("Letter")));
    assert!(not_letters.contains(&"zero".to_string()) && not_letters.contains(&"x".to_string()) && !not_letters.contains(&"a".to_string()));
    let caseless = with_rules(&font, &data, None, one("case", "is", json!("noCase")));
    assert!(caseless.contains(&"zero".to_string()) && !caseless.contains(&"A".to_string()));
    let custom = with_rules(&font, &data, None, one("hasCustomGlyphInfo", "is", json!(true)));
    assert!(custom.contains(&"x".to_string()) && !custom.contains(&"A".to_string()));
    let fewer = with_rules(&font, &data, None, one("countOfPaths", "<=", json!(1)));
    assert!(fewer.contains(&"B".to_string()) && !fewer.contains(&"A".to_string()));
    let more = with_rules(&font, &data, None, one("countOfPaths", ">", json!(1)));
    assert_eq!(more, vec![".notdef".to_string(), "A".to_string()]);
}

#[test]
fn groups_nest() {
    let (font, data) = (font(), data());
    let tree = json!({"all": [
        {"property": "case", "op": "is", "value": "upper"},
        {"none": [
            {"property": "glyphName", "op": "is", "value": "A"},
            {"any": [
                {"property": "glyphName", "op": "is", "value": "B"},
                {"property": "glyphName", "op": "is", "value": "C"},
            ]},
        ]},
    ]});
    let mut want = letters('D'..='Z');
    want.push("A-cy".into());
    assert_eq!(with_rules(&font, &data, None, tree), want);
    // Empty groups: All lets everything through, Any nothing, None everything.
    assert_eq!(with_rules(&font, &data, None, json!({"all": []})).len(), font.glyphs.len());
    assert!(with_rules(&font, &data, None, json!({"any": []})).is_empty());
    assert_eq!(with_rules(&font, &data, None, json!({"none": []})).len(), font.glyphs.len());
}

#[test]
fn count_rules_read_the_first_master_and_layer_rules_the_shown_one() {
    let (font, data) = (font(), data());
    // On m02, A has no path and B has one; the count rule still reads m01.
    let counted = with_rules(&font, &data, Some("m02"), one("countOfPaths", ">", json!(0)));
    assert_eq!(counted, vec![".notdef".to_string(), "A".to_string()]);
    let on_shown = parse_predicate("layer.countOfPaths > 0").unwrap();
    assert_eq!(with_expr(&font, &data, Some("m02"), &on_shown), vec!["B".to_string()]);
    assert_eq!(with_expr(&font, &data, Some("m01"), &on_shown), vec![".notdef".to_string(), "A".to_string()]);
    let annotated = one("hasAnnotations", "is", json!(true));
    assert_eq!(with_rules(&font, &data, Some("m02"), annotated.clone()), vec!["C".to_string()]);
    assert!(with_rules(&font, &data, Some("m01"), annotated).is_empty());
    assert!(Env::new(&font, &data, Some("m09")).is_err());
}

#[test]
fn a_custom_predicate_equals_the_rule_tree_it_mirrors() {
    let (font, data) = (font(), data());
    let tree = json!({"any": [
        {"all": [
            {"property": "case", "op": "is", "value": "upper"},
            {"property": "glyphName", "op": "beginsWith", "value": "A"},
        ]},
        {"property": "tags", "op": "is", "value": "draft"},
        {"property": "category", "op": "is", "value": "Number"},
        {"none": [{"property": "hasUnicode", "op": "is", "value": true}]},
    ]});
    let text = "(case == upper AND name beginswith \"A\") OR \"draft\" in tags OR category == 'Number' OR NOT hasUnicode";
    let from_tree = with_rules(&font, &data, None, tree.clone());
    let from_text = with_expr(&font, &data, None, &parse_predicate(text).unwrap());
    assert_eq!(from_tree, from_text);
    assert_eq!(from_tree, vec![".notdef", "A", "zero", "A-cy", "x.ss01"]);
    // A compiled tree prints as predicate text that reads back to the same result.
    for t in [
        tree,
        one("colorLabel", "is", json!("notSet")),
        one("glyphName", "matches", json!("[a-c]")),
        one("tags", "doesNotContain", json!("raf")),
        one("category", "isNot", json!("Letter/Uppercase")),
        one("layerColorLabel", "is", json!(3)),
    ] {
        let compiled = RuleTree::from_json(&t).unwrap().compile().unwrap();
        let text = compiled.to_string();
        let reread = parse_predicate(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
        for master in [None, Some("m02")] {
            assert_eq!(with_expr(&font, &data, master, &compiled), with_expr(&font, &data, master, &reread), "{text}");
        }
    }
}

#[test]
fn hostile_predicates_rules_and_patterns_fail_with_a_message() {
    let deep = format!("{}name == 'A'{}", "(".repeat(1000), ")".repeat(1000));
    assert!(parse_predicate(&deep).unwrap_err().0.contains("nested"));
    let nots = format!("{}hasUnicode", "NOT ".repeat(1000));
    assert!(parse_predicate(&nots).unwrap_err().0.contains("nested"));
    assert!(parse_predicate(&"name == 'A' OR ".repeat(2000)).is_err());
    for (text, needle) in [
        ("", "empty"),
        ("name ==", "value"),
        ("name == 'A", "quote"),
        ("weight > 3", "unknown attribute"),
        ("isHangulKeyGlyph == true", "not supported"),
        ("countOfPaths contains 'x'", "number"),
        ("case == huge", "one of"),
        ("name == 'A')", "after the end"),
        ("3 in name", "list attribute"),
    ] {
        let e = parse_predicate(text).unwrap_err();
        assert!(e.0.contains(needle), "{text}: {e}");
    }
    // Each is refused by itself, though the group it is wrapped in would make it an expression
    // that matches every name starting with `a` or ending in `b`.
    for pattern in ["a)|(b", "a)|(?:b"] {
        assert!(Pattern::new(pattern, false).is_err(), "{pattern}");
        assert!(parse_predicate(&format!("name matches '{pattern}'")).is_err(), "{pattern}");
        assert!(RuleTree::from_json(&one("glyphName", "matches", json!(pattern))).is_err(), "{pattern}");
    }
    let anywhere = Pattern::anywhere("old|ight", false).unwrap();
    assert!(anywhere.is_match("Bold Italic") && anywhere.is_match("Light") && !anywhere.is_match("Regular"));
    assert_ne!(anywhere, Pattern::new("old|ight", false).unwrap());
    let huge = "(?:a{1000}){1000}";
    assert!(Pattern::new(huge, false).is_err());
    assert!(Pattern::new(&"a".repeat(MAX_PATTERN_BYTES + 1), false).is_err());
    assert!(Matcher::new(&Search { query: huge.into(), regex: true, ..Search::default() }).is_err());
    assert!(RuleTree::from_json(&one("glyphName", "matches", json!(huge))).is_err());
    assert!(RuleTree::from_json(&one("custom", "is", json!(deep))).is_err());
    let mut nested = json!({"property": "hasUnicode", "op": "is", "value": true});
    for _ in 0..100 {
        nested = json!({"all": [nested]});
    }
    assert!(RuleTree::from_json(&nested).unwrap_err().0.contains("nested"));
    let wide = json!({"any": vec![json!({"property": "hasUnicode"}); MAX_RULES + 1]});
    assert!(RuleTree::from_json(&wide).is_err());
    for (tree, needle) in [
        (json!([]), "one key"),
        (json!({"all": [], "any": []}), "one key"),
        (json!({"all": [{"property": "weight"}]}), "unknown rule property"),
        (json!({"all": [{"property": "glyphName", "op": ">", "value": "A"}]}), "operators"),
        (json!({"all": [{"property": "countOfPaths", "op": "==", "value": "two"}]}), "number"),
        (json!({"all": [{"property": "category", "value": "Letters"}]}), "category"),
        (json!({"all": [{"property": "colorLabel", "value": 12}]}), "0 to 11"),
        (json!({"all": [{"property": "glyphName", "op": "is", "value": "A", "extra": 1}]}), "keys"),
    ] {
        let e = RuleTree::from_json(&tree).unwrap_err();
        assert!(e.0.contains(needle), "{tree}: {e}");
    }
}

#[test]
fn search_matches_names_code_points_characters_and_notes() {
    let (font, data) = (font(), data());
    let find = |query: &str, fields: &[SearchField], match_case: bool, regex: bool| {
        let m = Matcher::new(&Search { query: query.into(), fields: fields.to_vec(), match_case, regex }).unwrap();
        select(&font, &data, None, Selection { search: Some(m), ..Selection::default() })
    };
    use SearchField::{Name, Note, Unicode};
    assert_eq!(find("a-c", &[Name], false, false), vec!["A-cy"]);
    assert!(find("a-c", &[Name], true, false).is_empty());
    assert_eq!(find("0041", &[Unicode], false, false), vec!["A"]);
    assert_eq!(find("U+0410", &[], false, false), vec!["A-cy"]);
    assert_eq!(find("A", &[Unicode], false, false), vec!["A"]);
    assert_eq!(find("APEX", &[Note], false, false), vec!["A"]);
    assert!(find("apex", &[Name], false, false).is_empty());
    let one_char = find(".", &[Name], true, true);
    assert_eq!(one_char.len(), 52);
    assert_eq!(find("[Aa].*-CY", &[Name], false, true), vec!["A-cy"]);
    assert!(find("[Aa].*-CY", &[Name], true, true).is_empty());
    assert_eq!(find("04.0", &[Unicode], false, true), vec!["A-cy"]);
    assert_eq!(find("", &[], false, true).len(), font.glyphs.len());
}

#[test]
fn search_terms_hold_several_parts_and_characters_find_alternates() {
    let (font, data) = (font(), data());
    let find = |query: &str| {
        let m = Matcher::new(&Search { query: query.into(), ..Search::default() }).unwrap();
        select(&font, &data, None, Selection { search: Some(m), ..Selection::default() })
    };
    // Every part must match, in any order and any field.
    assert_eq!(find("cy a-"), vec!["A-cy"]);
    assert_eq!(find("  a-   cy "), vec!["A-cy"]);
    assert!(find("a-cy zero").is_empty());
    assert_eq!(find("0410 cy"), vec!["A-cy"]);
    // A character also finds the alternates of the glyph encoded with it.
    let unicode_only = Matcher::new(&Search { query: "x".into(), fields: vec![SearchField::Unicode], ..Search::default() }).unwrap();
    assert_eq!(select(&font, &data, None, Selection { search: Some(unicode_only), ..Selection::default() }), vec!["x", "x.ss01"]);
    assert_eq!(find("\u{0410}"), vec!["A-cy"]);
    assert_eq!(find("x ss01"), vec!["x.ss01"]);
    // The encoded glyph may have a suffix itself; a glyph that only shares its base is no alternate.
    let mut figures = Font::new("Figures");
    for (name, unicodes) in [("one.tf", vec![0x31]), ("one.tf.sc", vec![]), ("one.lf", vec![]), ("one.tfx", vec![])] {
        figures.add_glyph(name, unicodes, 600.0).unwrap();
    }
    let one_term = Matcher::new(&Search { query: "1".into(), ..Search::default() }).unwrap();
    assert_eq!(select(&figures, &data, None, Selection { search: Some(one_term), ..Selection::default() }), vec!["one.tf", "one.tf.sc"]);
}

fn filters() -> Vec<Filter> {
    let mut items = Vec::new();
    add_filter(&mut items, &[], Filter::List { name: "List".into(), glyphs: list_names(["C B", "A\nzz"]).unwrap() }).unwrap();
    add_filter(&mut items, &[], Filter::Smart { name: "Upper".into(), rules: RuleTree::from_json(&one("case", "is", json!("upper"))).unwrap() })
        .unwrap();
    add_filter(&mut items, &[], Filter::Folder { name: "Folder".into(), children: Vec::new() }).unwrap();
    let folder = vec!["Folder".to_string()];
    add_filter(&mut items, &folder, Filter::List { name: "Small a".into(), glyphs: vec!["a".into()] }).unwrap();
    add_filter(&mut items, &folder, Filter::Smart { name: "B".into(), rules: RuleTree::from_json(&one("glyphName", "is", json!("B"))).unwrap() })
        .unwrap();
    items
}

fn path(text: &str) -> Vec<String> {
    parse_path(&json!(text)).unwrap()
}

#[test]
fn sidebar_entries_combine_by_section() {
    let (font, data) = (font(), data());
    let items = filters();
    let catalog = Catalog::new(Env::new(&font, &data, None).unwrap()).with_filters(&items);
    let sel = |entries: &[&str]| catalog.select(&Selection { entries: entries.iter().copied().map(path).collect(), ..Selection::default() }).unwrap();
    // Union within Categories, intersection across sections.
    assert_eq!(sel(&["categories/Number", "categories/Separator"]), vec![".notdef", "space", "zero"]);
    assert_eq!(sel(&["categories/Letter", "languages/cyrillic"]), vec!["A-cy"]);
    assert_eq!(sel(&["languages/latin", "languages/cyrillic", "categories/Letter/Uppercase"]).len(), 27);
    // A list filter keeps its order and leaves out names the font lacks; filters intersect.
    assert_eq!(sel(&["filters/List"]), vec!["C", "B", "A"]);
    assert_eq!(sel(&["filters/Upper", "filters/List"]), vec!["C", "B", "A"]);
    assert_eq!(sel(&["filters/List", "filters/Folder/Small a"]), Vec::<String>::new());
    // A folder is the union of its contents, in glyph order.
    assert_eq!(sel(&["filters/Folder"]), vec!["B", "a"]);
    assert_eq!(sel(&["all"]).len(), font.glyphs.len());
    // Rules and search narrow the sidebar's result.
    let m = Matcher::new(&Search { query: "A".into(), fields: vec![SearchField::Name], match_case: true, regex: false }).unwrap();
    let got = catalog.select(&Selection { entries: vec![path("categories/Letter")], search: Some(m), ..Selection::default() }).unwrap();
    assert_eq!(got, vec!["A", "A-cy"]);
    for bad in ["nowhere", "categories/Letter/Tall", "filters/None", "languages/LATIN"] {
        assert!(catalog.resolve(&path(bad)).is_err(), "{bad}");
    }
}

#[test]
fn a_renamed_glyph_is_missing_by_name_and_present_by_code_point() {
    let (mut font, data) = (drawn(font()), data());
    font.glyph_mut("A").unwrap().name = "Alpha".into();
    // B is made of the letter, under its new name.
    for layer in &mut font.glyph_mut("B").unwrap().layers {
        for shape in &mut layer.shapes {
            if let Shape::Component(part) = shape {
                part.glyph = "Alpha".into();
            }
        }
    }
    let items = filters();
    let languages = vec![LanguageSet { id: "xx".into(), name: "Test".into(), script: "latin".into(), characters: vec![0x41, 0x42] }];
    let names = |by_name: bool| {
        let catalog = Catalog::new(Env::new(&font, &data, None).unwrap())
            .with_filters(&items)
            .with_languages(&languages)
            .unwrap()
            .with_missing_by_name(by_name);
        catalog.missing(&catalog.resolve(&path("languages/latin/xx")).unwrap()).map(|v| v.into_iter().map(|e| e.name).collect::<Vec<_>>())
    };
    assert_eq!(names(false), Some(vec![]));
    assert_eq!(names(true), Some(vec!["A".to_string()]));
    // The badges count what the missing list leaves.
    for (by_name, present) in [(false, 2), (true, 1)] {
        let catalog = Catalog::new(Env::new(&font, &data, None).unwrap()).with_languages(&languages).unwrap().with_missing_by_name(by_name);
        let sidebar = catalog.sidebar();
        let latin = sidebar[2].children.iter().find(|i| i.path == path("languages/latin")).unwrap();
        assert_eq!((latin.expected, latin.present), (Some(2), Some(present)), "by name: {by_name}");
        assert_eq!((latin.children[0].expected, latin.children[0].present), (Some(2), Some(present)), "by name: {by_name}");
    }
}

/// Script ids are not all lowercase words, and a glyph may store any text as its script.
#[test]
fn every_script_the_sidebar_lists_can_be_selected() {
    let (mut font, data) = (font(), data());
    for name in ["A-fraktur", "disc", "odd"] {
        font.add_glyph(name, vec![], 600.0).unwrap();
    }
    font.glyph_mut("disc").unwrap().info.script = Some("phaistosDisc".into());
    font.glyph_mut("odd").unwrap().info.script = Some("Tengwar (own)".into());
    let catalog = Catalog::new(Env::new(&font, &data, None).unwrap());
    let sidebar = catalog.sidebar();
    let listed: Vec<Vec<String>> = sidebar[2].children.iter().map(|i| i.path.clone()).collect();
    for item in &sidebar[2].children {
        let entry = catalog.resolve(&item.path).unwrap_or_else(|e| panic!("{:?}: {e}", item.path));
        assert_eq!(catalog.members(&entry).len(), item.count, "{:?}", item.path);
    }
    for (script, glyph) in [("Black Letter", "A-fraktur"), ("phaistosDisc", "disc"), ("Tengwar (own)", "odd")] {
        let path = vec!["languages".to_string(), script.to_string()];
        assert!(listed.contains(&path), "{script}: {listed:?}");
        assert_eq!(catalog.members(&catalog.resolve(&path).unwrap()), vec![glyph]);
    }
    assert!(check_script_id("old georgian", &data).is_ok() && check_script_id("klingon", &data).is_ok());
    assert!(check_script_id("Old Klingon", &data).is_err() && check_script_id("", &data).is_err());
}

#[test]
fn entries_with_a_known_set_list_their_missing_glyphs() {
    let (font, data) = (drawn(font()), data());
    let items = filters();
    let languages = vec![LanguageSet { id: "xx".into(), name: "Test".into(), script: "latin".into(), characters: vec![0x41, 0x42, 0xC4] }];
    let catalog = Catalog::new(Env::new(&font, &data, None).unwrap()).with_filters(&items).with_languages(&languages).unwrap();
    let missing = |p: &str| catalog.missing(&catalog.resolve(&path(p)).unwrap()).map(|v| v.into_iter().map(|e| e.name).collect::<Vec<_>>());
    assert_eq!(missing("filters/List"), Some(vec!["zz".to_string()]));
    assert_eq!(missing("languages/latin/xx"), Some(vec!["Adieresis".to_string()]));
    assert_eq!(missing("languages/latin"), Some(vec!["Adieresis".to_string()]));
    assert_eq!(missing("categories/Letter/Uppercase"), Some(vec!["Adieresis".to_string()]));
    assert_eq!(missing("languages/cyrillic"), None);
    assert_eq!(missing("filters/Upper"), None);
    let entry = catalog.resolve(&path("languages/latin/xx")).unwrap();
    assert_eq!(catalog.members(&entry), vec!["A", "B"]);

    let sidebar = catalog.sidebar();
    let find = |items: &[SidebarItem], p: &str| -> Option<SidebarItem> {
        fn walk(items: &[SidebarItem], want: &[String]) -> Option<SidebarItem> {
            for i in items {
                if i.path == want {
                    return Some(i.clone());
                }
                if let Some(found) = walk(&i.children, want) {
                    return Some(found);
                }
            }
            None
        }
        walk(items, &path(p))
    };
    let upper = find(&sidebar, "categories/Letter/Uppercase").unwrap();
    assert_eq!((upper.count, upper.expected, upper.present), (27, Some(3), Some(2)));
    let list = find(&sidebar, "filters/List").unwrap();
    assert_eq!((list.count, list.expected, list.present), (3, Some(4), Some(3)));
    assert_eq!(find(&sidebar, "filters/Folder").unwrap().count, 2);
    assert_eq!(find(&sidebar, "languages/latin/xx").unwrap().label, "Test");
    assert_eq!(find(&sidebar, "categories/Number/Decimal Digit").unwrap().count, 1);
    assert!(find(&sidebar, "languages/greek").is_some(), "a default script is listed without glyphs");

    // A shared index gives the same entries; one built from other glyph data lends only its sets.
    let shared = Arc::new(languages.clone());
    let json = |items: Vec<SidebarItem>| serde_json::to_value(items).unwrap();
    let names = |c: &Catalog, p: &str| c.missing(&c.resolve(&path(p)).unwrap()).map(|v| v.into_iter().map(|e| e.name).collect::<Vec<_>>());
    let own_data = Arc::new(super::tests::data());
    let own = LanguageIndex::new(shared.clone(), own_data.clone()).unwrap();
    assert!(own.is_for(&shared, &own_data));
    let with_own = Catalog::new(Env::new(&font, &own_data, None).unwrap()).with_filters(&items).with_language_index(&own);
    assert_eq!(json(with_own.sidebar()), json(sidebar.clone()));
    let renamed = GlyphData::with_custom_files(&[br#"<glyphData><glyph name="Aumlaut" unicode="00C4" category="Letter"/></glyphData>"#]).unwrap();
    let other = LanguageIndex::new(shared.clone(), Arc::new(renamed)).unwrap();
    assert!(!other.is_for(&shared, &data));
    let with_other = Catalog::new(Env::new(&font, &data, None).unwrap()).with_filters(&items).with_language_index(&other);
    assert_eq!(names(&with_other, "languages/latin/xx"), Some(vec!["Adieresis".to_string()]));
    assert_eq!(json(with_other.sidebar()), json(sidebar));
}

#[test]
fn groups_files_add_entries() {
    let (font, data) = (drawn(font()), data());
    let text = r#"{
categories = (
{ name = Mine; list = (B, A, "Ä"); },
{ name = Pred; predicate = "name beginswith 'x'"; subGroup = ( { name = Inner; list = (a); } ); },
{ name = Bad; predicate = "weight == 1"; },
{ list = (A); }
);
languages = ( { name = Cyr; script = cyrillic; } );
}"#;
    let (groups, problems) = parse_groups(text, &data).unwrap();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert_eq!(groups.categories.len(), 2);
    let catalog = Catalog::new(Env::new(&font, &data, None).unwrap()).with_groups(&groups);
    let entry = catalog.resolve(&path("categories/Mine")).unwrap();
    assert_eq!(catalog.members(&entry), vec!["A", "B"]);
    assert_eq!(catalog.missing(&entry).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>(), vec!["Adieresis"]);
    assert_eq!(catalog.members(&catalog.resolve(&path("categories/Pred")).unwrap()), vec!["x", "x.ss01"]);
    assert_eq!(catalog.members(&catalog.resolve(&path("categories/Pred/Inner")).unwrap()), vec!["a"]);
    assert_eq!(catalog.members(&catalog.resolve(&path("languages/Cyr")).unwrap()), vec!["A-cy"]);
    assert!(parse_groups("{ categories = (", &data).is_err());
    assert!(parse_groups(&" ".repeat(MAX_GROUPS_BYTES + 1), &data).is_err());
}

#[test]
fn every_groups_row_is_selected_by_its_own_path() {
    let (font, data) = (font(), data());
    let long = "n".repeat(MAX_FILTER_NAME_BYTES);
    let text = format!(
        r#"{{
categories = (
{{ name = Twin; list = (A); }},
{{ name = Twin; list = (B); subGroup = ( {{ name = In; list = (a); }}, {{ name = In; list = (x); }} ); }},
{{ name = "Twin 2"; list = (C); }},
{{ name = Letter; list = (D); }},
{{ name = {long}; list = (E); }},
{{ name = {long}; list = (F); }}
);
languages = ( {{ name = latin; list = (G); }} );
}}"#
    );
    let (groups, problems) = parse_groups(&text, &data).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let catalog = Catalog::new(Env::new(&font, &data, None).unwrap()).with_groups(&groups);
    fn rows(items: &[SidebarItem], out: &mut Vec<Vec<String>>) {
        for item in items {
            if item.kind == "group" {
                out.push(item.path.clone());
            }
            rows(&item.children, out);
        }
    }
    let mut paths = Vec::new();
    rows(&catalog.sidebar(), &mut paths);
    let cut = format!("categories/{} 2", "n".repeat(MAX_FILTER_NAME_BYTES - 2));
    let long_path = format!("categories/{long}");
    let cases = [
        ("categories/Twin", "A"),
        ("categories/Twin 3", "B"),
        ("categories/Twin 3/In", "a"),
        ("categories/Twin 3/In 2", "x"),
        ("categories/Twin 2", "C"),
        ("categories/Letter 2", "D"),
        (long_path.as_str(), "E"),
        (cut.as_str(), "F"),
        ("languages/latin 2", "G"),
    ];
    assert_eq!(paths, cases.iter().map(|(p, _)| path(p)).collect::<Vec<_>>());
    for (p, glyph) in cases {
        assert_eq!(catalog.members(&catalog.resolve(&path(p)).unwrap()), vec![glyph], "{p}");
    }
    assert!(catalog.members(&catalog.resolve(&path("languages/latin")).unwrap()).len() > 1, "the script keeps its path");
}

#[test]
fn the_filter_tree_is_edited_by_path() {
    let mut items = filters();
    assert!(add_filter(&mut items, &[], Filter::Folder { name: "List".into(), children: vec![] }).is_err(), "names are unique");
    assert!(add_filter(&mut items, &path("List"), Filter::Folder { name: "X".into(), children: vec![] }).is_err(), "a list is no folder");
    assert_eq!(rename_filter(&mut items, &path("Folder/B"), " Bee ").unwrap(), path("Folder/Bee"));
    assert!(rename_filter(&mut items, &path("Folder/Bee"), "Small a").is_err());
    assert_eq!(move_filter(&mut items, &path("List"), &path("Folder"), 0).unwrap(), path("Folder/List"));
    assert_eq!(filter_at(&items, &path("Folder/List")).unwrap().kind(), "list");
    assert!(move_filter(&mut items, &path("Folder"), &path("Folder"), 0).is_err(), "not into itself");
    assert!(move_filter(&mut items, &path("Upper"), &[], 5).is_err(), "index out of range");
    let before = items.clone();
    assert!(move_filter(&mut items, &path("Upper"), &path("Nowhere"), 0).is_err());
    assert_eq!(items, before, "a refused move changes nothing");
    assert_eq!(move_filter(&mut items, &path("Upper"), &[], 1).unwrap(), path("Upper"));
    assert_eq!(items.iter().map(Filter::name).collect::<Vec<_>>(), vec!["Folder", "Upper"]);
    let removed = remove_filter(&mut items, &path("Folder")).unwrap();
    assert_eq!(removed.kind(), "folder");
    assert_eq!(items.len(), 1, "a folder takes its contents with it");
    // Folders nest at most MAX_FOLDER_DEPTH deep.
    let mut deep = Vec::new();
    let mut parent: Vec<String> = Vec::new();
    for i in 0..MAX_FOLDER_DEPTH {
        parent = add_filter(&mut deep, &parent, Filter::Folder { name: format!("f{i}"), children: vec![] }).unwrap();
    }
    assert!(add_filter(&mut deep, &parent, Filter::List { name: "too deep".into(), glyphs: vec![] }).is_err());
    assert!(list_names(["a\u{1}"]).is_err());
    assert_eq!(list_names(["a b", "b c"]).unwrap(), vec!["a", "b", "c"]);
    // The tree survives the JSON round trip the settings store makes.
    let items = filters();
    let back: Vec<Filter> = serde_json::from_value(serde_json::to_value(&items).unwrap()).unwrap();
    assert_eq!(back, items);
}

/// A pair counts for the glyph it names and for the glyphs of a group it names, on the side that faces the pair.
#[test]
fn a_kerning_pair_counts_for_glyphs_and_their_groups() {
    let (mut font, data) = (font(), data());
    font.glyph_mut("B").unwrap().kern_groups.right = Some("B".into());
    font.glyph_mut("C").unwrap().kern_groups.left = Some("B".into());
    let master = font.masters[0].id.clone();
    std::sync::Arc::make_mut(&mut font.kerning).ltr.set(&master, "@MMK_L_B", "A", -10.0);
    let kerned = with_rules(&font, &data, None, one("hasKerningPairs", "is", json!(true)));
    assert_eq!(kerned, vec!["A".to_string(), "B".to_string()]);
}

#[test]
fn spacing_rules() {
    let (mut font, data) = (font(), data());
    font.glyph_mut("A").unwrap().info.metrics_keys.left = Some("=H".into());
    font.glyph_mut("B").unwrap().layers[1].info.metrics_keys.width = Some("=600".into());
    font.glyph_mut("C").unwrap().kern_groups.right = Some("C".into());
    font.glyph_mut("D").unwrap().kern_groups.top = Some("D".into());
    let keys = with_rules(&font, &data, None, one("hasMetricsKeys", "is", json!(true)));
    assert_eq!(keys, vec!["A".to_string(), "B".to_string()], "a key on any layer counts");
    let groups = with_rules(&font, &data, None, one("hasKerningGroups", "is", json!(true)));
    assert_eq!(groups, vec!["C".to_string(), "D".to_string()], "vertical groups count");
    let ungrouped = with_rules(&font, &data, None, one("hasKerningGroups", "isNot", json!(true)));
    assert_eq!(ungrouped.len(), font.glyphs.len() - 2);

    let tree = RuleTree::from_json(&one("metricsKeysOutOfSync", "is", json!(true))).unwrap().compile().unwrap();
    let selection = Selection { rules: Some(tree), ..Selection::default() };
    let without_set = Catalog::new(Env::new(&font, &data, None).unwrap()).select(&selection).unwrap();
    assert!(without_set.is_empty(), "no set given: nothing is out of sync");
    let stale: HashSet<String> = ["B".to_string(), "missing".to_string()].into_iter().collect();
    let env = Env::new(&font, &data, None).unwrap().with_out_of_sync(&stale);
    assert_eq!(Catalog::new(env).select(&selection).unwrap(), vec!["B".to_string()]);

    let custom = with_expr(&font, &data, None, &parse_predicate("hasMetricsKeys AND NOT hasKerningGroups").unwrap());
    assert_eq!(custom, vec!["A".to_string(), "B".to_string()]);
}

/// Metrics Keys Invalid reads the caller's set; Has Background Image looks at every layer and at
/// the layer backgrounds (`smartFilter.rule.metricsKeysInvalid`, `smartFilter.rule.hasBackgroundImage`).
#[test]
fn invalid_keys_and_background_image_rules() {
    let (mut font, data) = (font(), data());
    font.glyph_mut("A").unwrap().layers[0].info.image = Some(glyphcraft_model::Image::default());
    font.glyph_mut("B").unwrap().layers[1].info.background =
        Some(glyphcraft_model::Background { image: Some(glyphcraft_model::Image::default()), ..Default::default() });
    let images = with_rules(&font, &data, None, one("hasBackgroundImage", "is", json!(true)));
    assert_eq!(images, vec!["A".to_string(), "B".to_string()]);
    let none = with_rules(&font, &data, None, one("hasBackgroundImage", "isNot", json!(true)));
    assert_eq!(none.len(), font.glyphs.len() - 2);

    let tree = RuleTree::from_json(&one("metricsKeysInvalid", "is", json!(true))).unwrap().compile().unwrap();
    let selection = Selection { rules: Some(tree), ..Selection::default() };
    assert!(Catalog::new(Env::new(&font, &data, None).unwrap()).select(&selection).unwrap().is_empty(), "no set given: no invalid keys");
    let bad: HashSet<String> = ["C".to_string()].into_iter().collect();
    let env = Env::new(&font, &data, None).unwrap().with_invalid_keys(&bad);
    assert_eq!(Catalog::new(env).select(&selection).unwrap(), vec!["C".to_string()]);
}

/// Has Components, Contains Component, Has Anchors, Has Corners and Is Auto-Aligned read the
/// layer of the shown master (`smartFilter.rule.hasComponents` and the four after it).
#[test]
fn component_rules_read_the_shown_masters_layer() {
    let (mut font, data) = (font(), data());
    {
        let mut c = font.glyph_mut("C").unwrap();
        c.layers[1].anchors.push(glyphcraft_model::Anchor::new("top", 100.0, 700.0));
    }
    {
        let mut d = font.glyph_mut("D").unwrap();
        let mut dict = glyphcraft_plist::Dict::new();
        dict.insert("type", glyphcraft_plist::Value::String("Corner".into()));
        d.layers[0].info.hints.push(glyphcraft_model::Hint::new(glyphcraft_model::Family::Glyphs, glyphcraft_plist::Value::Dict(dict)));
    }
    {
        let mut e = font.glyph_mut("E").unwrap();
        e.layers[0].shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Component(Component::new("B", 0.0, 0.0))];
    }
    let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<String>>();
    let total = font.glyphs.len();
    let m01 = Some("m01");
    assert_eq!(with_rules(&font, &data, m01, one("hasComponents", "is", json!(true))), names(&["B", "E"]));
    assert_eq!(with_rules(&font, &data, m01, one("hasComponents", "is", json!(false))).len(), total - 2);
    assert!(with_rules(&font, &data, Some("m02"), one("hasComponents", "is", json!(true))).is_empty(), "m02 of B holds a path only");
    assert_eq!(with_rules(&font, &data, m01, one("containsComponent", "is", json!("A"))), names(&["B", "E"]));
    assert_eq!(with_rules(&font, &data, m01, one("containsComponent", "is", json!("B"))), names(&["E"]));
    assert_eq!(with_rules(&font, &data, m01, one("containsComponent", "isNot", json!("A"))).len(), total - 2);
    assert!(with_rules(&font, &data, m01, one("containsComponent", "is", json!("Z"))).is_empty());
    assert_eq!(with_rules(&font, &data, Some("m02"), one("hasAnchors", "is", json!(true))), names(&["C"]));
    assert!(with_rules(&font, &data, m01, one("hasAnchors", "is", json!(true))).is_empty());
    assert_eq!(with_rules(&font, &data, m01, one("hasCorners", "is", json!(true))), names(&["D"]));
    assert!(with_rules(&font, &data, Some("m02"), one("hasCorners", "is", json!(true))).is_empty());
    assert_eq!(with_rules(&font, &data, m01, one("isAutoAligned", "is", json!(true))), names(&["B", "E"]));
    assert!(with_rules(&font, &data, Some("m02"), one("isAutoAligned", "is", json!(true))).is_empty());
    assert!(with_rules(&font, &data, m01, one("isAutoAlignedEverywhere", "is", json!(true))).is_empty(), "m02 has no aligned component");
    font.glyph_mut("A").unwrap().layers[0].info.vert_origin = Some(-40.0);
    font.glyph_mut("A").unwrap().layers[0].info.image = Some(glyphcraft_model::Image::default());
    assert_eq!(with_rules(&font, &data, m01, one("verticalOrigin", "<", json!(0))), names(&["A"]));
    assert_eq!(with_rules(&font, &data, m01, one("countOfImages", ">", json!(0))), names(&["A"]));
    // The rule and its predicate spelling select the same glyphs.
    let spelled = parse_predicate("layer.hasComponent.B AND layer.hasComponents").unwrap();
    assert_eq!(with_expr(&font, &data, m01, &spelled), names(&["E"]));
    let compiled = RuleTree::from_json(&one("containsComponent", "is", json!("B"))).unwrap().compile().unwrap();
    let reread = parse_predicate(&compiled.to_string()).unwrap();
    assert_eq!(with_expr(&font, &data, m01, &reread), names(&["E"]));
}

/// Has Hints, Has PostScript Hints and Has TrueType Hints read the layer of the shown master
/// (`smartFilter.rule.hasHints` and the two after it). Stems and ghosts count as PostScript hints
/// by name or by the number older files store; TrueType instructions count when they name their
/// points; corner components and detached instructions count as neither.
#[test]
fn hint_rules_read_the_shown_masters_layer() {
    use glyphcraft_plist::{Dict, Number, Value as P};
    let hint = |pairs: &[(&str, P)]| {
        let mut d = Dict::new();
        for (k, v) in pairs {
            d.insert(*k, v.clone());
        }
        glyphcraft_model::Hint::new(glyphcraft_model::Family::Glyphs, P::Dict(d))
    };
    let s = |t: &str| P::String(t.into());
    let node = s("{0, 0}");
    let (mut font, data) = (font(), data());
    let mut put = |glyph: &str, layer: usize, h: glyphcraft_model::Hint| font.glyph_mut(glyph).unwrap().layers[layer].info.hints.push(h);
    put("A", 0, hint(&[("type", s("Stem")), ("horizontal", P::Number(Number::int(1))), ("place", s("{100, 80}"))]));
    put("B", 0, hint(&[("type", P::Number(Number::int(-1))), ("place", s("{700, -20}"))]));
    put("C", 0, hint(&[("type", s("TTSnap")), ("origin", node.clone())]));
    put("C", 1, hint(&[("type", s("TTStem")), ("origin", node.clone())]));
    put("D", 0, hint(&[("type", s("Corner")), ("origin", node.clone())]));
    put("E", 1, hint(&[("type", s("TTDelta")), ("target", node.clone())]));
    let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<String>>();
    let rule = |master: &str, property: &str| with_rules(&font, &data, Some(master), one(property, "is", json!(true)));
    assert_eq!(rule("m01", "hasHints"), names(&["A", "B", "C"]));
    assert_eq!(rule("m01", "hasPostScriptHints"), names(&["A", "B"]));
    assert_eq!(rule("m01", "hasTrueTypeHints"), names(&["C"]));
    assert_eq!(rule("m02", "hasHints"), names(&["E"]), "C's stem on m02 names one point only");
    assert!(rule("m02", "hasPostScriptHints").is_empty());
    let unhinted = with_rules(&font, &data, Some("m01"), one("hasHints", "isNot", json!(true)));
    assert_eq!(unhinted.len(), font.glyphs.len() - 3);
    // The predicate spellings: per layer, and over every layer of the glyph.
    let spelled = parse_predicate("layer.hasTrueTypeHints OR layer.hasPostScriptHints").unwrap();
    assert_eq!(with_expr(&font, &data, Some("m01"), &spelled), names(&["A", "B", "C"]));
    assert_eq!(with_expr(&font, &data, None, &parse_predicate("hasTrueTypeHints").unwrap()), names(&["C", "E"]));
    let compiled = RuleTree::from_json(&one("hasPostScriptHints", "is", json!(true))).unwrap().compile().unwrap();
    assert_eq!(with_expr(&font, &data, Some("m01"), &parse_predicate(&compiled.to_string()).unwrap()), names(&["A", "B"]));
}

/// Master Compatible reads the incompatible set the caller gives; Has Special Layers holds for
/// intermediate and alternate layers; the built-in Incompatible masters filter lists the set
/// (`smartFilter.rule.masterCompatible`, `smartFilter.rule.hasSpecialLayers`,
/// `compatibility.smartFilterIncompatibleMasters`).
#[test]
fn master_compatible_and_special_layer_rules_and_the_incompatible_masters_filter() {
    let (mut font, data) = (font(), data());
    {
        let mut e = font.glyph_mut("E").unwrap();
        let mut brace = Layer::new("m01", 600.0);
        brace.id = "brace".into();
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(400.0)]);
        e.layers.push(brace);
    }
    let special = with_rules(&font, &data, None, one("hasSpecialLayers", "is", json!(true)));
    assert_eq!(special, vec!["E".to_string()]);

    let all = with_rules(&font, &data, None, one("masterCompatible", "is", json!(true)));
    assert_eq!(all.len(), font.glyphs.len(), "no set given: every glyph is compatible");
    let incompatible: HashSet<String> = ["B".to_string(), "missing".to_string()].into_iter().collect();
    let env = Env::new(&font, &data, None).unwrap().with_incompatible(&incompatible);
    let compatible = RuleTree::from_json(&one("masterCompatible", "is", json!(true))).unwrap().compile().unwrap();
    let shown = Catalog::new(env).select(&Selection { rules: Some(compatible), ..Selection::default() }).unwrap();
    assert_eq!(shown.len(), font.glyphs.len() - 1);
    assert!(!shown.contains(&"B".to_string()));

    let defaults = default_filters();
    validate_filters(&defaults).unwrap();
    let env = Env::new(&font, &data, None).unwrap().with_incompatible(&incompatible);
    let catalog = Catalog::new(env).with_filters(&defaults);
    let entry = Selection { entries: vec![path("filters/Incompatible masters")], ..Selection::default() };
    assert_eq!(catalog.select(&entry).unwrap(), vec!["B".to_string()]);
    let predicate = with_expr(&font, &data, None, &parse_predicate("NOT masterCompatible").unwrap());
    assert!(predicate.is_empty(), "the predicate key reads the same set, empty here");
}

#[test]
fn a_filter_file_lists_its_entries_and_keeps_unreadable_ones() {
    // Outlines in both masters for A, which B is made of, and for C.
    let (font, data) = (drawn(font()), data());
    let text = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><array>
<dict><key>name</key><string>Exported</string><key>predicate</key><string>export == 1 AND script == "cyrillic"</string></dict>
<dict><key>name</key><string>Marks</string><key>list</key><array><string>C</string><string>B</string><string>zz</string></array></dict>
<dict><key>name</key><string>Scripted</string><key>predicate</key><string>weight == 1</string></dict>
<dict><key>name</key><string>Empty</string></dict>
<dict><key>name</key><string>Marks</string><key>list</key><array/></dict>
<dict><key>list</key><array/></dict>
</array></plist>"#;
    let (file, problems) = parse_filter_file("Mine", text, MAX_FILTERS).unwrap();
    assert_eq!(file.filters.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Exported", "Marks", "Scripted", "Empty"]);
    // The two unreadable rules, the repeated name and the entry without one.
    assert_eq!(problems.len(), 4, "{problems:?}");
    let files = vec![file];
    let catalog = Catalog::new(Env::new(&font, &data, None).unwrap()).with_filter_files(&files);
    let sel = |entries: &[&str]| catalog.select(&Selection { entries: entries.iter().copied().map(path).collect(), ..Selection::default() }).unwrap();
    assert_eq!(sel(&["fileFilters/Mine/Exported"]), ["A-cy"]);
    assert_eq!(sel(&["fileFilters/Mine/Marks"]), ["C", "B"]);
    assert!(sel(&["fileFilters/Mine/Scripted"]).is_empty());
    assert!(sel(&["fileFilters/Mine/Marks", "fileFilters/Mine/Exported"]).is_empty());
    // The title is the union of the entries, in glyph order.
    let all = sel(&["fileFilters/Mine"]);
    assert!(all.len() == 3 && ["A-cy", "B", "C"].iter().all(|n| all.iter().any(|a| a == n)), "{all:?}");
    assert!(catalog.resolve(&path("fileFilters/Other/Marks")).is_err());
    assert!(catalog.resolve(&path("fileFilters")).is_err());

    let sidebar = catalog.sidebar();
    let section = sidebar.last().unwrap();
    assert_eq!((section.path.join("/"), section.kind), ("fileFilters/Mine".to_string(), "section"));
    let marks = &section.children[1];
    assert_eq!((marks.kind, marks.count, marks.present, marks.expected), ("list", 2, Some(2), Some(3)));
    assert!(section.children[2].problem.is_some() && section.children[2].count == 0);
}

#[test]
fn a_filter_file_that_cannot_be_read_is_an_error() {
    assert!(parse_filter_file("T", "{ name = x; }", 8).is_err());
    assert!(parse_filter_file("T", "<plist><array>", 8).is_err());
    assert!(parse_filter_file("T", &" ".repeat(MAX_FILTER_FILE_BYTES + 1), 8).is_err());
    // Unusable entries are bounded too: each leaves a message.
    let junk = format!("({}{{name = late; list = (A);}})", "0, ".repeat(50_000));
    let (file, problems) = parse_filter_file("T", &junk, MAX_FILTERS).unwrap();
    assert_eq!((file.filters.len(), problems.len()), (0, MAX_FILTERS + 1));
    let (file, problems) = parse_filter_file("T", "({name = a; list = (A);}, {name = b; list = (B);})", 1).unwrap();
    assert_eq!((file.filters.len(), problems.len()), (1, 1), "{problems:?}");
}

#[test]
fn a_block_counts_what_it_shows() {
    let (mut font, data) = (font(), data());
    // By name and code, by code alone, by name alone, and two glyphs of one character.
    for (name, codes) in [("uni4E00", vec![0x4E00]), ("one-han", vec![0x4E8C, 0x4E8D]), ("uni4E03", vec![]), ("seven.alt", vec![0x4E00])] {
        font.add_glyph(name, codes, 1000.0).unwrap();
    }
    let font = drawn(font);
    let catalog = Catalog::new(Env::new(&font, &data, None).unwrap()).with_visible_scripts(&["han".to_string()]);
    let sidebar = catalog.sidebar();
    let han = sidebar[2].children.iter().find(|i| i.path == path("languages/han")).unwrap();
    let blocks: Vec<&SidebarItem> = han.children.iter().filter(|i| i.kind == "block").collect();
    assert!(blocks.iter().any(|i| (i.count, i.present) == (4, Some(4))), "four glyphs, and four characters");
    for item in blocks {
        assert_eq!(catalog.members(&catalog.resolve(&item.path).unwrap()).len(), item.count, "{:?}", item.path);
    }
}

#[test]
fn search_finds_a_glyph_by_its_code_or_production_name_whatever_it_is_called() {
    let mut font = Font::new("Codes");
    font.add_glyph("verticallineabovecomb", vec![0x30D], 0.0).unwrap();
    font.add_glyph("face", vec![0x1F600], 600.0).unwrap();
    font.add_glyph("f_i", vec![], 600.0).unwrap();
    let data = data();
    let find = |query: &str| {
        let made = [("f_i".to_owned(), "uni00660069".to_owned())].into();
        let m = Matcher::new(&Search { query: query.into(), ..Search::default() }).unwrap().produced(made);
        select(&font, &data, None, Selection { search: Some(m), ..Selection::default() })
    };
    for query in ["030d", "030D", "U+030D", "u+030d", "0x030d", "uni030D"] {
        assert_eq!(find(query), vec!["verticallineabovecomb"], "{query}");
    }
    assert_eq!(find("u1F600"), vec!["face"]);
    assert_eq!(find("uni00660069"), vec!["f_i"]);
}

#[test]
fn the_exact_name_is_nearest() {
    let mut names = vec!["nine", "N", "ene", "n"];
    names.sort_by_key(|name| crate::closeness(name, "n"));
    assert_eq!(names, ["n", "N", "nine", "ene"]);
}
