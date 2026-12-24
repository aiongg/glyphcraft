#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use super::sets::Sets;
use super::*;

const FEATURE: EntryRef = EntryRef { kind: EntryKind::Feature, index: 0 };

fn entry(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

fn rules_of(code: &str) -> EntryRules {
    read(FEATURE, &entry("calt", code), "feature:calt:", MAX_RULES)
}

fn texts(code: &str, items: &[Item]) -> Vec<String> {
    items.iter().map(|i| code[i.span.clone()].to_string()).collect()
}

/// Each rule as `kind before | input | after > results`.
fn shapes(code: &str) -> Vec<String> {
    rules_of(code)
        .rules
        .iter()
        .map(|r| {
            let part = |items: &[Item]| texts(code, items).join(" ");
            let p = &r.pattern;
            format!("{} {} | {} | {} > {}", r.kind.label(), part(&p.before), part(&p.input), part(&p.after), part(&r.results))
        })
        .collect()
}

#[test]
fn every_kind_of_rule_is_read() {
    let code = "sub a by b;\nsub f i by f_i;\nsub f_i by f i;\nsub a from [a.alt b];\nsub a by NULL;\ndelete b;\n\
                sub [x y] a' @Tall by a.alt;\nignore sub a b' c;\nsub a' lookup up b;\nrsub a b' c by d;\nlookup up;\ninclude(more.fea);\n";
    assert_eq!(
        shapes(code),
        [
            "single  | a |  > b",
            "ligature  | f i |  > f_i",
            "multiple  | f_i |  > f i",
            "alternates  | a |  > [a.alt b]",
            "delete  | a |  > ",
            "delete  | b |  > ",
            "contextual [x y] | a | @Tall > a.alt",
            "exception a | b | c > ",
            "contextual  | a | b > ",
            "contextual a | b | c > d",
            "lookup  |  |  > ",
            "text  |  |  > ",
        ]
    );
    let rules = rules_of(code).rules;
    assert_eq!(rules[6].change, Some(RuleKind::Single));
    assert_eq!(rules[6].pattern.after[0].class.as_deref(), Some("Tall"));
    assert_eq!((rules[8].change, rules[8].pattern.input[0].lookups.clone()), (None, vec!["up".to_string()]));
    assert!(rules[9].reverse);
    assert_eq!(&code[rules[10].span.clone()], "lookup up;");
}

#[test]
fn moving_and_spacing_rules_are_read_with_their_amounts() {
    let code = "pos a -20;\npos a b <0 0 -30 0>;\nenum pos @A b 5;\npos cursive a <anchor 0 0> <anchor NULL>;\n\
                pos base a <anchor 1 2> mark @TOP <anchor 3 4> mark @LOW;\npos a' 10 b;\npos a (wght=100:1 wght=900:9);\n";
    let read = rules_of(code);
    let kinds: Vec<_> = read.rules.iter().map(|r| r.position.map(Position::label)).collect();
    let want = ["single", "pair", "pair", "cursive", "markToBase", "contextual", "single"];
    assert_eq!(kinds, want.map(Some));
    let amounts = |n: usize| read.rules[n].amounts.iter().map(|a| (&code[a.span.clone()], a.item, a.mark.as_deref())).collect::<Vec<_>>();
    assert_eq!(amounts(1), [("<0 0 -30 0>", Some(1), None)]);
    assert!(read.rules[2].each);
    assert_eq!(amounts(4), [("<anchor 1 2>", Some(0), Some("TOP")), ("<anchor 3 4>", Some(0), Some("LOW"))]);
    assert_eq!(amounts(6), [("(wght=100:1 wght=900:9)", Some(0), None)]);
}

#[test]
fn a_rule_knows_its_language_lookup_flags_condition_and_build() {
    let code = "sub a by b;\nlookup one {\n  lookupflag IgnoreMarks;\n  sub b by c;\n} one;\nscript latn;\nlanguage TRK AZE exclude_dflt;\nsub c by d;\n\
                #ifdef VARIABLE\ncondition 500 < wght;\nsub d by e;\n#endif\ncondition;\nsub e by f;\n";
    let read = rules_of(code);
    let place = |n: usize| read.rules[n].place.clone();
    assert_eq!((place(0).feature.as_deref(), place(0).script.clone()), (Some("calt"), None));
    assert_eq!((place(1).lookup.as_deref(), place(1).flags.as_str()), (Some("one"), "IgnoreMarks"));
    assert_eq!((place(2).script.as_deref(), place(2).languages.join(" ")), (Some("latn"), "TRK AZE".to_string()));
    // `script` ends the flags.
    assert_eq!(place(2).flags, "");
    assert_eq!((place(3).condition.as_deref(), place(3).build), (Some("500 < wght"), Build::Variable));
    assert_eq!((place(4).condition.clone(), place(4).build), (None, Build::Every));
}

#[test]
fn an_id_stays_when_other_code_changes_and_equal_rules_differ() {
    let before = rules_of("sub a by b;\nsub c by d;\nsub c by d;\n").rules;
    let after = rules_of("# new\nsub x by y;\n\nsub  c  by  d ;\nsub a by b;\nlookup l { sub c by d; } l;\n").rules;
    assert_eq!(before[0].id, after[2].id);
    assert_eq!(before[1].id, after[1].id);
    assert_eq!(before[2].id, format!("{}.2", before[1].id));
    // The same words in a lookup are another rule.
    assert_ne!(before[1].id, after[3].id);
}

#[test]
fn rules_between_the_marks_have_a_maker_and_a_mark_without_an_end_marks_nothing() {
    let code = "sub a by b;\n# GlyphCraft rules: Features\nsub b by c;\n# GlyphCraft rules end\n# GlyphCraft rules: Joins\nsub c by d;\n";
    let read = rules_of(code);
    let makers: Vec<_> = read.rules.iter().map(|r| r.maker.as_deref()).collect();
    assert_eq!(makers, [None, Some("Features"), None]);
}

#[test]
fn sets_follow_classes_ranges_and_mark_classes() {
    let mut features = Features::default();
    features.classes.push(entry("Low", "a b"));
    features.classes.push(entry("Loop", "@Loop a"));
    let code = "@All = [@Low one.a-one.c $[any] ];\nmarkClass [x y] <anchor 0 0> @TOP;\nmarkClass z <anchor 0 0> @TOP;\n\
                sub @All by [@Low nope];\nsub @Loop' @TOP by @Missing;\n";
    features.features.push(entry("calt", code));
    let read = vec![(FEATURE, read(FEATURE, &features.features[0], "", MAX_RULES))];
    let token = |t: &str| (t == "$[any]").then(|| vec!["t".to_string()]);
    let known = |_: &str| false;
    let mut sets = Sets::new(&features, &read, &known, &token);
    let mut of = |item: &Item| {
        let set = sets.item(FEATURE, code, item);
        (set.names.join(" "), set.complete)
    };
    let rules = &read[0].1.rules;
    assert_eq!(of(&rules[0].pattern.input[0]), ("a b one.a one.b one.c t".to_string(), true));
    assert_eq!(of(&rules[1].pattern.input[0]), ("a".to_string(), false));
    assert_eq!(of(&rules[1].pattern.after[0]), ("x y z".to_string(), true));
    assert_eq!(of(&rules[1].results[0]), (String::new(), false));
}

#[test]
fn hostile_code_is_read_without_harm() {
    for code in [
        "sub",
        "sub ;",
        "sub [a b",
        "} } ; { ; }",
        "sub ' a by b;",
        "sub a' b c' by d;",
        "ignore sub , ;",
        "pos <<<;",
        "pos mark;",
        "enum;",
        "lookup {",
        "lookup;",
        "script;",
        "condition",
        "foo { bar { sub a by b; } } foo;",
        "# GlyphCraft rules end",
        "table GDEF { sub a by b; } GDEF;",
        "sub é by \u{1F600};",
        "anon x { sub a by b; # GlyphCraft rules: A\n } x;",
    ] {
        let read = rules_of(code);
        for rule in &read.rules {
            assert!(code.get(rule.span.clone()).is_some(), "{code}");
        }
    }
    // Deep braces and many rules end at the limits.
    assert!(rules_of(&"lookup a { ".repeat(50_000)).rules.is_empty());
    let many = read(FEATURE, &entry("calt", &"sub a by b;".repeat(20)), "", 5);
    assert_eq!((many.rules.len(), many.truncated), (5, true));
    assert_eq!(rules_of(&format!("sub {} by b;", "a ".repeat(MAX_ITEMS + 1))).rules[0].kind, RuleKind::Text);
}
